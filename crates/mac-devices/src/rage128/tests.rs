use super::*;

/// Mac OS X's Radeon driver copies by register: a source-copy ROP in
/// `DP_GUI_MASTER_CNTL` (`0x42CC_36F3`, as captured), `SRC_Y_X`, then
/// `DST_Y_X` and `DST_HEIGHT_WIDTH`, which starts the copy.
#[test]
fn a_register_copy_through_dst_height_width() {
    let mut r = Rage128::radeon7500();
    r.vram.fill(0);
    let mut w = |o: u32, v: u32| r.write(o, v, 0xFFFF_FFFF);
    // One 32-bit surface of 64 pixels a row at 0.
    let po = (256 / 64) << 22;
    w(reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF);
    w(reg::SRC_PITCH_OFFSET, po);
    w(reg::DST_PITCH_OFFSET, po);
    w(reg::DP_GUI_MASTER_CNTL, 0x42CC_36F3);
    w(reg::SRC_Y_X, 1 << 16 | 2);
    w(reg::DST_Y_X, 5 << 16 | 10);
    let px = |r: &Rage128, x: usize, y: usize| {
        let i = y * 256 + x * 4;
        u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
    };
    for (x, y, v) in [(2, 1, 0x11), (4, 1, 0x22), (2, 2, 0x33), (4, 2, 0x44)] {
        let i = y * 256 + x * 4;
        r.vram[i..i + 4].copy_from_slice(&u32::to_le_bytes(v));
    }
    r.write(reg::DST_HEIGHT_WIDTH, 2 << 16 | 3, 0xFFFF_FFFF);
    assert_eq!(px(&r, 10, 5), 0x11);
    assert_eq!(px(&r, 12, 5), 0x22);
    assert_eq!(px(&r, 10, 6), 0x33);
    assert_eq!(px(&r, 12, 6), 0x44);
    assert_eq!(px(&r, 13, 6), 0, "three wide");
    assert!(r.cce_unknown.is_empty());
}

/// The Mac OS driver's highlight at 32 bits, as it was captured from a
/// click on a row of Drive Setup's list: four fills by register, each
/// under a colour compare, that swap the background with the highlight
/// colour and leave every other pixel alone.
fn highlight(r: &mut Rage128, yx: u32, hw: u32) {
    const WHITE: u32 = 0x00FF_FFFF;
    const LAVENDER: u32 = 0x00CC_CCFF;
    let mut w = |o: u32, v: u32| r.write(o, v, 0xFFFF_FFFF);
    // Clear the top byte wherever it is not clear.
    w(reg::DP_GUI_MASTER_CNTL, 0x72F0_36D0);
    w(reg::CLR_CMP_CNTL, 0x500);
    w(reg::CLR_CMP_CLR_DST, LAVENDER);
    w(reg::CLR_CMP_MASK, 0xFF00_0000);
    w(reg::DP_BRUSH_FRGD_CLR, 0);
    w(reg::DP_WRITE_MASK, 0xFF00_0000);
    w(reg::DST_Y_X, yx);
    w(reg::DST_HEIGHT_WIDTH, hw);
    // Background to the highlight colour, marked in the top byte.
    w(reg::DP_GUI_MASTER_CNTL, 0x72F0_36D0);
    w(reg::CLR_CMP_CNTL, 0x400);
    w(reg::CLR_CMP_CLR_DST, WHITE);
    w(reg::CLR_CMP_MASK, WHITE);
    w(reg::DP_BRUSH_FRGD_CLR, 0x8000_0000 | LAVENDER);
    w(reg::DST_Y_X, yx);
    w(reg::DST_HEIGHT_WIDTH, hw);
    // What was the highlight colour already (unmarked) to background.
    w(reg::DP_GUI_MASTER_CNTL, 0x72F0_36D0);
    w(reg::CLR_CMP_CNTL, 0x400);
    w(reg::CLR_CMP_CLR_DST, LAVENDER);
    w(reg::DP_BRUSH_FRGD_CLR, WHITE);
    w(reg::DP_WRITE_MASK, WHITE);
    w(reg::DST_Y_X, yx);
    w(reg::DST_HEIGHT_WIDTH, hw);
    // The marked pixels again, without the write-mask reset.
    w(reg::DP_GUI_MASTER_CNTL, 0x32F0_36D0);
    w(reg::CLR_CMP_CNTL, 0x400);
    w(reg::CLR_CMP_CLR_DST, 0x8000_0000 | LAVENDER);
    w(reg::DP_BRUSH_FRGD_CLR, LAVENDER);
    w(reg::DST_Y_X, yx);
    w(reg::DST_HEIGHT_WIDTH, hw);
}

/// ATI's driver for `ATY,Rage128y` draws pictures (icons, list rows,
/// pop-up menus) through the second copy of the registers, which it
/// finds `CONFIG_REG_APER_SIZE` past the first: a 32-byte burst into
/// the command FIFO's port sets a blit up with type-0 packets, the
/// last of them `DST_HEIGHT_WIDTH`, and the pixels follow through
/// `HOST_DATA0`-`7` and `HOST_DATA_LAST`, big-endian 16-bit pairs,
/// clipped by the scissor (the driver's burst, captured from Monitors,
/// on a smaller screen).
#[test]
fn a_blit_started_through_the_registers_takes_its_pixels_from_host_data() {
    let mut r = Rage128::new();
    assert_eq!(r.read(reg::CONFIG_REG_APER_SIZE), REG_FILE);
    let hi = REG_FILE;
    // The second copy is the same registers.
    r.write(hi + reg::DEFAULT_PITCH, 5, !0);
    assert_eq!(r.read(reg::DEFAULT_PITCH), 5);
    // A 16x8 screen at 16 bits, host pixels big-endian.
    let w = |r: &mut Rage128, o: u32, v: u32| r.write(o, v, !0);
    w(&mut r, reg::DEFAULT_OFFSET, 0);
    w(&mut r, reg::DEFAULT_PITCH, 2);
    w(&mut r, reg::DEFAULT_SC_BOTTOM_RIGHT, 8 << 16 | 16);
    w(&mut r, reg::DP_DATATYPE, 1 << 29);
    // The scissor from x 2; a 4x2 rectangle at (1, 3).
    let burst = [
        0x0000_051B, // DP_GUI_MASTER_CNTL
        0x73CC_33F8,
        0x0001_05BB, // SC_TOP_LEFT, SC_BOTTOM_RIGHT
        0x0000_0002,
        0x0007_000F,
        0x0001_050E, // DST_Y_X, DST_HEIGHT_WIDTH
        3 << 16 | 1,
        2 << 16 | 4,
    ];
    for (k, v) in (0u32..).zip(burst) {
        w(&mut r, hi + reg::PM4_FIFO_DATA_EVEN + 4 * k, v);
    }
    assert_eq!(r.register_blits, 1);
    // Two pixels a dword as the processor stores them (big-endian),
    // seen as the little-endian word.
    let pair = |a: u16, b: u16| u32::from(b.swap_bytes()) << 16 | u32::from(a.swap_bytes());
    let rows = [
        [0x7FFF, 0x001F, 0x03E0, 0x7C00],
        [0x1111, 0x2222, 0x3333, 0x4444],
    ];
    w(&mut r, hi + reg::HOST_DATA0, pair(rows[0][0], rows[0][1]));
    w(
        &mut r,
        hi + reg::HOST_DATA0 + 4,
        pair(rows[0][2], rows[0][3]),
    );
    w(&mut r, hi + reg::HOST_DATA7, pair(rows[1][0], rows[1][1]));
    w(
        &mut r,
        hi + reg::HOST_DATA_LAST,
        pair(rows[1][2], rows[1][3]),
    );
    let px = |r: &Rage128, x: usize, y: usize| {
        let a = (y * 16 + x) * 2;
        u16::from_le_bytes([r.vram[a], r.vram[a + 1]])
    };
    for y in 0..8 {
        for x in 0..16 {
            let want = if (3..5).contains(&y) && (2..5).contains(&x) {
                rows[y - 3][x - 1]
            } else {
                0
            };
            assert_eq!(px(&r, x, y), want, "({x}, {y})");
        }
    }
    assert!(r.cce_unknown.is_empty());
    // Host data with no blit waiting changes nothing.
    let before = r.vram[..256].to_vec();
    w(&mut r, reg::HOST_DATA_LAST, 0xFFFF_FFFF);
    assert_eq!(r.vram[..256], before[..]);
}

/// A pitch/offset dword: pitch in units of 8 pixels, offset in 32 bytes.
fn pitch_offset(pitch8: u32, offset: u32) -> u32 {
    pitch8 << 21 | offset >> 5
}

/// A 16-bit pixel of video RAM.
fn px16(r: &Rage128, offset: usize, pitch: usize, x: usize, y: usize) -> u16 {
    let a = offset + (y * pitch + x) * 2;
    u16::from_le_bytes([r.vram[a], r.vram[a + 1]])
}

/// A type-0 packet: `data` into consecutive registers from `reg`.
fn type0(reg: u32, data: &[u32]) -> Vec<u32> {
    let mut p = vec![(data.len() as u32 - 1) << 16 | reg >> 2];
    p.extend_from_slice(data);
    p
}

/// Mac OS X 10.2's `ATIRage128` puts a window on the screen with type-0
/// packets in an indirect buffer: the GMC and scissor through their
/// `_C` copies, the surfaces' pitch/offset, then `SRC_X_Y`, `DST_X_Y`
/// and `DST_WIDTH_HEIGHT`, whose write starts the copy (the sequence
/// from a trace of the Setup Assistant, on a smaller screen). With a
/// ROP that leaves the source out the same registers fill.
#[test]
fn a_copy_started_through_dst_width_height_moves_a_window_surface_to_the_screen() {
    let mut r = Rage128::new();
    // The driver's first write: no default clip.
    r.write(reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF, !0);
    let (src, dst) = (0x1_0000usize, 0x2_0000usize);
    for y in 0..16 {
        for x in 0..16 {
            let a = src + (y * 16 + x) * 2;
            r.vram[a..a + 2].copy_from_slice(&(0x100 + (y * 16 + x) as u16).to_le_bytes());
        }
    }
    // Copy, 1-5-5-5, both pitch/offsets and the scissor from the
    // registers, no brush: the driver's GMC.
    let gmc = 0x52CC_33FB;
    let (tl, br) = (2 << 16 | 5, 10 << 16 | 20);
    let mut ib = type0(reg::DP_GUI_MASTER_CNTL_C, &[gmc]);
    ib.extend(type0(
        reg::SRC_PITCH_OFFSET,
        &[pitch_offset(2, src as u32), pitch_offset(4, dst as u32)],
    ));
    ib.extend(type0(reg::SC_TOP_LEFT_C, &[tl, br]));
    // 6x5 from (1, 2) to (4, 1).
    ib.extend(type0(
        reg::SRC_X_Y,
        &[1 << 16 | 2, 4 << 16 | 1, 6 << 16 | 5],
    ));
    ib.push(0x8000_0000); // a type-2 filler
    r.execute_buffer(&ib);
    assert_eq!(r.register_copies, 1);
    assert!(r.cce_unknown.is_empty(), "{:X?}", r.cce_unknown);
    assert_eq!(r.reg(reg::DP_GUI_MASTER_CNTL), gmc);
    assert_eq!(
        (r.reg(reg::SC_TOP_LEFT), r.reg(reg::SC_BOTTOM_RIGHT)),
        (tl, br)
    );
    for y in 0..12 {
        for x in 0..16 {
            let inside = (5..10).contains(&x) && (2..6).contains(&y);
            let want = if inside {
                0x100 + ((y + 1) * 16 + x - 3) as u16
            } else {
                0
            };
            assert_eq!(px16(&r, dst, 32, x, y), want, "({x}, {y})");
        }
    }
    // A solid fill (brush 13, ROP PATCOPY) at (12, 3), 3x2, in the
    // brush's colour.
    let fill = 1 << 28 | 0xF0 << 16 | 3 << 12 | 3 << 8 | 13 << 4 | 2;
    let mut ib = type0(reg::DP_GUI_MASTER_CNTL_C, &[fill]);
    ib.extend(type0(reg::DP_BRUSH_FRGD_CLR, &[0x7C00]));
    ib.extend(type0(reg::DST_X_Y, &[12 << 16 | 3, 3 << 16 | 2]));
    r.execute_buffer(&ib);
    assert_eq!(r.register_copies, 2);
    let red: Vec<_> = (0..16)
        .flat_map(|x| (0..8).map(move |y| (x, y)))
        .filter(|&(x, y)| px16(&r, dst, 32, x, y) == 0x7C00)
        .collect();
    assert_eq!(red, [(12, 3), (12, 4), (13, 3), (13, 4), (14, 3), (14, 4)]);
}

/// The scaler's registers, as Mac OS X sets them: the source's format
/// in `SCALE_3D_DATATYPE`, a write to `SCALE_DST_HEIGHT_WIDTH` starts
/// it. The Setup Assistant's film is `VYUY422` doubled; a colour
/// pointer is `ARGB4444` blended over the screen by its alpha.
#[test]
fn the_scaler_started_through_its_registers_converts_and_blends() {
    let mut r = Rage128::new();
    let w = |r: &mut Rage128, o: u32, v: u32| r.write(o, v, !0);
    let (src, dst) = (0x3_0000usize, 0x2_0000usize);
    w(&mut r, reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF);
    w(&mut r, reg::DP_GUI_MASTER_CNTL_C, 0x52CC_B3FB);
    w(&mut r, reg::DST_PITCH_OFFSET, pitch_offset(4, dst as u32));
    w(&mut r, reg::SC_TOP_LEFT_C, 0);
    w(&mut r, reg::SC_BOTTOM_RIGHT_C, 0x00FF_00FF);
    // Y0 U Y1 V: white, then black; doubled to 4x2 at (0, 2),
    // replicated (`SCALE_3D_CNTL` bit 8), then filtered as Mac OS X's
    // Setup Assistant asks (2).
    r.vram[src..src + 4].copy_from_slice(&[235, 128, 16, 128]);
    w(&mut r, reg::SCALE_3D_CNTL, 1 << 8);
    w(&mut r, reg::MISC_3D_STATE_CNTL_REG, 0x0000_0100);
    w(&mut r, reg::SCALE_3D_DATATYPE, 11);
    w(&mut r, reg::SCALE_SRC_HEIGHT_WIDTH, 1 << 16 | 2);
    w(&mut r, reg::SCALE_OFFSET_0, src as u32);
    w(&mut r, reg::SCALE_PITCH, 1);
    w(&mut r, reg::SCALE_X_INC, 0x8000);
    w(&mut r, reg::SCALE_Y_INC, 0x8000);
    w(&mut r, reg::SCALE_HACC, 0);
    w(&mut r, reg::SCALE_DST_X_Y, 2);
    w(&mut r, reg::SCALE_DST_HEIGHT_WIDTH, 2 << 16 | 4);
    assert_eq!(r.register_scales, 1);
    for y in 2..4 {
        let row: Vec<_> = (0..5).map(|x| px16(&r, dst, 32, x, y)).collect();
        assert_eq!(row, [0x7FFF, 0x7FFF, 0, 0, 0], "row {y}");
    }
    w(&mut r, reg::SCALE_3D_CNTL, 2);
    w(&mut r, reg::SCALE_DST_HEIGHT_WIDTH, 2 << 16 | 4);
    for y in 2..4 {
        let row: Vec<_> = (0..5).map(|x| px16(&r, dst, 32, x, y)).collect();
        // Halfway between white and black (128 of 255), and the last
        // column the edge's texel again.
        assert_eq!(row, [0x7FFF, 0x4210, 0, 0, 0], "filtered row {y}");
    }
    w(&mut r, reg::SCALE_3D_CNTL, 0xC000_0002);
    // Half-transparent red, clear, opaque green over blue.
    for x in 0..3 {
        let a = dst + x * 2;
        r.vram[a..a + 2].copy_from_slice(&0x001Fu16.to_le_bytes());
    }
    for (k, v) in [0x8F00u16, 0x0FFF, 0xF0F0].into_iter().enumerate() {
        let a = src + k * 2;
        r.vram[a..a + 2].copy_from_slice(&v.to_le_bytes());
    }
    w(&mut r, reg::MISC_3D_STATE_CNTL_REG, 0x0054_0100);
    w(&mut r, reg::SCALE_3D_DATATYPE, 15);
    w(&mut r, reg::SCALE_X_INC, 0x10000);
    w(&mut r, reg::SCALE_Y_INC, 0x10000);
    w(&mut r, reg::SCALE_DST_X_Y, 0);
    w(&mut r, reg::SCALE_DST_HEIGHT_WIDTH, 1 << 16 | 3);
    let row: Vec<_> = (0..3).map(|x| px16(&r, dst, 32, x, 0)).collect();
    // Red 136 and blue 119 of 255: 17 and 14 of 31.
    assert_eq!(row, [17 << 10 | 14, 0x001F, 0x03E0]);
    assert_eq!(r.sw_cursor, Some((0, 0, 3, 1)));
    // ARGB8888 (6), as Mac OS X scales its 16 by 16 I-beam: clear
    // around the shape (it was an opaque black square), black where
    // opaque.
    for x in 5..8 {
        let a = dst + (32 + x) * 2;
        r.vram[a..a + 2].copy_from_slice(&0x7FFFu16.to_le_bytes());
    }
    for (k, v) in [0x0000_0000u32, 0xFF00_0000, 0x8000_00FF]
        .into_iter()
        .enumerate()
    {
        let a = src + k * 4;
        r.vram[a..a + 4].copy_from_slice(&v.to_le_bytes());
    }
    w(&mut r, reg::SCALE_3D_DATATYPE, 6);
    w(&mut r, reg::SCALE_DST_X_Y, 0x0005_0001);
    w(&mut r, reg::SCALE_DST_HEIGHT_WIDTH, 1 << 16 | 3);
    let row: Vec<_> = (5..8).map(|x| px16(&r, dst, 32, x, 1)).collect();
    // White under the clear texel, black, and half blue over white:
    // red and green 127 of 255 (15 of 31), blue full.
    assert_eq!(row, [0x7FFF, 0, 15 << 10 | 15 << 5 | 31]);
    assert_eq!(r.sw_cursor, Some((5, 1, 3, 1)));
    assert!(r.cce_unknown.is_empty(), "{:X?}", r.cce_unknown);
}

#[test]
fn the_drivers_highlight_swaps_background_and_highlight_colour() {
    let mut r = Rage128::new();
    // A 16-pixel-wide screen at 32 bits, at the start of video RAM.
    r.write(reg::DEFAULT_OFFSET, 0, 0xFFFF_FFFF);
    r.write(reg::DEFAULT_PITCH, 2, 0xFFFF_FFFF);
    r.write(reg::DEFAULT_SC_BOTTOM_RIGHT, 8 << 16 | 16, 0xFFFF_FFFF);
    let px = |r: &Rage128, x: usize, y: usize| {
        let a = (y * 16 + x) * 4;
        u32::from_le_bytes([r.vram[a], r.vram[a + 1], r.vram[a + 2], r.vram[a + 3]])
    };
    // White everywhere, black "text" at (3, 2) and (4, 2).
    for a in 0..16 * 8 {
        let v: u32 = if a == 2 * 16 + 3 || a == 2 * 16 + 4 {
            0
        } else {
            0x00FF_FFFF
        };
        r.vram[a * 4..a * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let before = r.vram[..16 * 8 * 4].to_vec();
    // Rows 2-3, columns 1-12.
    highlight(&mut r, 2 << 16 | 1, 2 << 16 | 12);
    assert_eq!(r.register_fills, 4);
    for y in 0..8 {
        for x in 0..16 {
            let inside = (2..4).contains(&y) && (1..13).contains(&x);
            let text = y == 2 && (x == 3 || x == 4);
            let want = match (inside, text) {
                (_, true) => 0,
                (true, false) => 0x00CC_CCFF,
                (false, false) => 0x00FF_FFFF,
            };
            assert_eq!(px(&r, x, y) & 0x00FF_FFFF, want, "({x}, {y})");
        }
    }
    // The same again takes the highlight away.
    highlight(&mut r, 2 << 16 | 1, 2 << 16 | 12);
    for a in 0..16 * 8 {
        assert_eq!(
            r.vram[a * 4..a * 4 + 3],
            before[a * 4..a * 4 + 3],
            "pixel {a}"
        );
    }
    assert!(r.cce_unknown.is_empty());
}

#[test]
fn pll_palette_memory_size_and_mode_registers() {
    let mut r = Rage128::new();
    assert_eq!(r.read(reg::CONFIG_MEMSIZE), VRAM_BYTES as u32);
    // PLL register 3 written with the write-enable bit, then read.
    r.write(reg::CLOCK_CNTL_INDEX, 0x83, 0xFF);
    r.write(reg::CLOCK_CNTL_DATA, 0x1234, 0xFFFF_FFFF);
    r.write(reg::CLOCK_CNTL_INDEX, 0x03, 0xFF);
    assert_eq!(r.read(reg::CLOCK_CNTL_DATA), 0x1234);
    // Without the bit the write is ignored.
    r.write(reg::CLOCK_CNTL_DATA, 0x5678, 0xFFFF_FFFF);
    assert_eq!(r.read(reg::CLOCK_CNTL_DATA), 0x1234);
    // Palette entries in turn.
    r.write(reg::PALETTE_INDEX, 0x10, 0xFF);
    r.write(reg::PALETTE_DATA, 0x00FF_8000, 0xFFFF_FFFF);
    r.write(reg::PALETTE_DATA, 0x0000_00FF, 0xFFFF_FFFF);
    assert_eq!(r.palette[0x10], [0xFF, 0x80, 0x00]);
    assert_eq!(r.palette[0x11], [0, 0, 0xFF]);
    // 1024x768 at 8 bits, pitch 1024.
    r.write(reg::CRTC_H_TOTAL_DISP, 127 << 16, 0xFFFF_FFFF);
    r.write(reg::CRTC_V_TOTAL_DISP, 767 << 16, 0xFFFF_FFFF);
    r.write(reg::CRTC_PITCH, 128, 0xFFFF_FFFF);
    assert_eq!(r.mode(), None, "CRTC off");
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 2 << 8, 0xFFFF_FFFF);
    assert_eq!(r.mode(), Some((1024, 768, 8, 0, 1024)));
    // The vertical blank interrupt.
    r.write(reg::GEN_INT_CNTL, 1, 0xFFFF_FFFF);
    r.vblank();
    assert!(r.irq());
    r.write(reg::GEN_INT_STATUS, 1, 0xFFFF_FFFF);
    assert!(!r.irq());
}

/// `GPIO_MONID` with pins 0-3 in use: `en` pins driven, `out` levels.
fn monid(r: &mut Rage128, en: u32, out: u32) {
    r.write(0x68, 0x0F00_0000 | en << 16 | out, 0xFFFF_FFFF);
}

/// The level of each pin (bits 3-0).
fn pins(r: &mut Rage128) -> u32 {
    r.read(0x68) >> 8 & 0xF
}

#[test]
fn the_sense_lines_give_apple_sense_codes() {
    use crate::ddc::Monitor;
    // What the Mac OS driver does: read undriven, then drive A, B and C
    // (pins 1, 2, 0) low in turn and read the other two.
    let code = |m: Monitor| {
        let mut r = Rage128::new();
        r.monitor = m;
        monid(&mut r, 0, 0);
        let p = pins(&mut r);
        let line = |p: u32, pin: u32| p >> pin & 1;
        let sense = line(p, 1) << 2 | line(p, 2) << 1 | line(p, 0);
        let mut ext = 0;
        for (driven, others) in [(1, [2, 0]), (2, [1, 0]), (0, [1, 2])] {
            monid(&mut r, 1 << driven, 0);
            let p = pins(&mut r);
            ext = ext << 2 | line(p, others[0]) << 1 | line(p, others[1]);
        }
        (sense, ext)
    };
    assert_eq!(code(Monitor::MULTISCAN_21), (6, 0x23));
    assert_eq!(code(Monitor::VGA), (7, 0x17));
    assert_eq!(code(Monitor::NONE), (7, 0x3F));
    assert_eq!(code(Monitor::RGB_21).0, 0);
}

/// The first eight bytes of the EDID as a driver reads them over DDC
/// on `GPIO_MONID` pins `(scl, sda)`; `None` if nobody acknowledges the
/// EEPROM's address.
fn edid_head(r: &mut Rage128, (scl, sda): (u32, u32)) -> Option<Vec<u8>> {
    // Open drain: a pin is low while enabled with a 0 written.
    let set = |r: &mut Rage128, c: bool, d: bool| {
        let en = u32::from(!c) << scl | u32::from(!d) << sda;
        monid(r, en, 0);
    };
    let level = |r: &mut Rage128| pins(r) >> sda & 1 != 0;
    let byte_out = |r: &mut Rage128, b: u8| -> bool {
        for i in (0..8).rev() {
            let bit = b >> i & 1 != 0;
            set(r, false, bit);
            set(r, true, bit);
            set(r, false, bit);
        }
        set(r, false, true);
        set(r, true, true);
        let ack = !level(r);
        set(r, false, true);
        ack
    };
    let byte_in = |r: &mut Rage128, last: bool| -> u8 {
        let mut v = 0u8;
        for _ in 0..8 {
            set(r, false, true);
            set(r, true, true);
            v = v << 1 | u8::from(level(r));
        }
        set(r, false, last);
        set(r, true, last);
        set(r, false, last);
        v
    };
    let start = |r: &mut Rage128| {
        set(r, true, true);
        set(r, true, false);
        set(r, false, false);
    };
    start(r);
    if !byte_out(r, 0xA0) || !byte_out(r, 0x00) {
        return None;
    }
    start(r);
    byte_out(r, 0xA1).then(|| (0..8).map(|k| byte_in(r, k == 7)).collect())
}

#[test]
fn the_edid_is_read_over_ddc_on_gpio_monid() {
    let mut r = Rage128::new();
    let got = edid_head(&mut r, (DDC_SCL, DDC_SDA)).expect("the EEPROM answers at $50");
    assert_eq!(got, crate::ddc::edid()[..8]);
    assert_eq!(got, [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
    // Without an EEPROM nobody answers.
    let mut r = Rage128::new();
    r.ddc.image.clear();
    assert_eq!(edid_head(&mut r, (DDC_SCL, DDC_SDA)), None);
}

/// The Radeon's VGA connector: its DDC port (`GPIO_VGA_DDC`, SDA in
/// bit 0 and SCL in bit 1, enables in bits 16 and 17, levels in bits 8
/// and 9) reaches the monitor's EEPROM; the DVI port has nothing on it.
#[test]
fn the_radeon_reads_the_edid_on_its_vga_ddc_port() {
    fn head(r: &mut Rage128, port: u32) -> Option<Vec<u8>> {
        let set = |r: &mut Rage128, c: bool, d: bool| {
            r.write(port, u32::from(!c) << 17 | u32::from(!d) << 16, !0);
        };
        let level = |r: &mut Rage128| r.read(port) >> 8 & 1 != 0;
        let byte_out = |r: &mut Rage128, b: u8| -> bool {
            for i in (0..8).rev() {
                let bit = b >> i & 1 != 0;
                set(r, false, bit);
                set(r, true, bit);
                set(r, false, bit);
            }
            set(r, false, true);
            set(r, true, true);
            let ack = !level(r);
            set(r, false, true);
            ack
        };
        let byte_in = |r: &mut Rage128, last: bool| -> u8 {
            let mut v = 0u8;
            for _ in 0..8 {
                set(r, false, true);
                set(r, true, true);
                v = v << 1 | u8::from(level(r));
            }
            set(r, false, last);
            set(r, true, last);
            set(r, false, last);
            v
        };
        let start = |r: &mut Rage128| {
            set(r, true, true);
            set(r, true, false);
            set(r, false, false);
        };
        start(r);
        if !byte_out(r, 0xA0) || !byte_out(r, 0x00) {
            return None;
        }
        start(r);
        byte_out(r, 0xA1).then(|| (0..8).map(|k| byte_in(r, k == 7)).collect())
    }
    let mut r = Rage128::radeon7500();
    assert_eq!(
        head(&mut r, radeon::GPIO_VGA_DDC).as_deref(),
        Some(&crate::ddc::edid()[..8])
    );
    let mut r = Rage128::radeon7500();
    assert_eq!(head(&mut r, radeon::GPIO_DVI_DDC), None);
    // GPIO_MONID is not wired to the EEPROM: ATI's driver writes it
    // between the VGA port's steps, and a transfer survives that.
    let mut r = Rage128::radeon7500();
    r.write(0x68, 0, !0);
    r.write(radeon::GPIO_VGA_DDC, 1 << 16, !0);
    r.write(0x68, 0, !0);
    assert_eq!(
        r.read(radeon::GPIO_VGA_DDC) & 0x100,
        0,
        "SDA still held low"
    );
    // The lines' levels: both high with nothing driven.
    let mut r = Rage128::radeon7500();
    assert_eq!(r.read(radeon::GPIO_VGA_DDC) & 0x300, 0x300);
    r.write(radeon::GPIO_VGA_DDC, 1 << 17, !0);
    assert_eq!(r.read(radeon::GPIO_VGA_DDC) & 0x300, 0x100, "SCL held low");
}

/// The Radeon's 30-bit palette port: 10 bits a component, the top 8
/// kept, the index advancing after each entry; read back as written
/// (less the two low bits of each component).
#[test]
fn the_radeon_loads_its_palette_through_the_30_bit_port() {
    let mut r = Rage128::radeon7500();
    r.write(reg::PALETTE_INDEX, 0x10, 0xFF);
    r.write(
        radeon::PALETTE_30_DATA,
        0x3FF << 20 | 0x200 << 10 | 0x004,
        !0,
    );
    r.write(radeon::PALETTE_30_DATA, 0x3FC, !0);
    assert_eq!(r.palette[0x10], [0xFF, 0x80, 0x01]);
    assert_eq!(r.palette[0x11], [0, 0, 0xFF]);
    r.write(reg::PALETTE_INDEX, 0x10, 0xFF);
    assert_eq!(
        r.read(radeon::PALETTE_30_DATA),
        0x3FC << 20 | 0x200 << 10 | 0x004
    );
    // The Rage 128 has no such port: plain storage.
    let mut r = Rage128::new();
    r.write(radeon::PALETTE_30_DATA, 0x3FF << 20, !0);
    assert_eq!(r.palette[0], [0, 0, 0]);
}

/// The Radeon's CRTC from 8 to 16 and 32 bits a pixel as ATI's driver
/// switches it: the picture starts at `DISPLAY_BASE_ADDR` in the
/// chip's space less where `MC_FB_LOCATION` puts video RAM, plus
/// `CRTC_OFFSET`; the Mac OS's big-endian pixels go in through the
/// aperture `SURFACE_CNTL` swaps for the depth.
#[test]
fn the_radeon_switches_modes_and_shows_big_endian_pixels() {
    let mut r = Rage128::radeon7500();
    assert_eq!(r.read(reg::CONFIG_MEMSIZE), radeon::VRAM_BYTES as u32);
    assert_eq!(r.read(radeon::MC_STATUS) & 7, 7, "memory powered up");
    let fb_base = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
    let set = |r: &mut Rage128, w: u32, h: u32, pix: u32, base: u32| {
        r.write(reg::CRTC_H_TOTAL_DISP, (w / 8 - 1) << 16, !0);
        r.write(reg::CRTC_V_TOTAL_DISP, (h - 1) << 16, !0);
        r.write(reg::CRTC_PITCH, w / 8, !0);
        r.write(radeon::DISPLAY_BASE_ADDR, fb_base + base, !0);
        r.write(reg::CRTC_OFFSET, 0, !0);
        r.write(reg::CRTC_GEN_CNTL, 1 << 25 | pix << 8, !0);
    };
    // 8 bits: indices through the palette, no swapping.
    set(&mut r, 640, 480, 2, 0);
    assert_eq!(r.mode(), Some((640, 480, 8, 0, 640)));
    r.palette[7] = [1, 2, 3];
    r.fb_write(0, 0x0007_0000, 4);
    let (w, h, px) = r.frame_xrgb().expect("on");
    assert_eq!((w, h), (640, 480));
    assert_eq!(px[..4], [0, 0x01_0203, 0, 0]);
    // 16 bits (x1r5g5b5) at a second page, aperture 0 swapping 16-bit
    // pixels: a big-endian 0x7C00 is pure red.
    set(&mut r, 1024, 768, 3, 0x10_0000);
    r.write(radeon::SURFACE_CNTL, radeon::NONSURF_AP0_SWP_16BPP, !0);
    assert_eq!(r.mode(), Some((1024, 768, 15, 0x10_0000, 2048)));
    r.fb_write(0x10_0000, 0x7C00_03E0, 4);
    let (_, _, px) = r.frame_xrgb().expect("on");
    assert_eq!(px[..2], [0xFF_0000, 0x00_FF00]);
    // 32 bits through aperture 1 (swapping 32-bit pixels), aperture 0
    // left unswapped: a big-endian xRGB word shows as written.
    set(&mut r, 1600, 1200, 6, 0x80_0000);
    r.write(radeon::SURFACE_CNTL, radeon::NONSURF_AP1_SWP_32BPP, !0);
    assert_eq!(r.mode(), Some((1600, 1200, 32, 0x80_0000, 6400)));
    r.fb_write(radeon::APERTURE + 0x80_0000, 0x0012_3456, 4);
    let (w, h, px) = r.frame_xrgb().expect("on");
    assert_eq!((w, h, px[0]), (1600, 1200, 0x12_3456));
    assert_eq!(r.fb_read(0x80_0000, 4), 0x5634_1200, "aperture 0 unswapped");
    // Off: no picture.
    r.write(reg::CRTC_GEN_CNTL, 0, !0);
    assert_eq!(r.mode(), None);
}

/// The Radeon's colour cursor (`CRTC_GEN_CNTL` cursor mode 3, as Mac
/// OS X's ATI driver sets it): ARGB words counted from the displayed
/// frame's base, blended by their premultiplied alpha; a clear pixel
/// leaves the picture alone. Mode 0 stays the 2-bit masks.
#[test]
fn the_radeons_source_byte_swap_applies_to_host_data() {
    // ATI's Mac OS 9 driver sends 32-bit host-data pixels little-endian
    // with DP_SRC_ENDIAN 2; the Rage 128 has no such register.
    let mut r = Rage128::radeon7500();
    assert!(!r.engine_defaults().host_big_endian);
    r.write(crate::radeon_cp::SRC_ENDIAN, 2, !0);
    assert!(r.engine_defaults().host_big_endian);
    let mut r = Rage128::new();
    r.write(crate::radeon_cp::SRC_ENDIAN, 2, !0);
    assert!(!r.engine_defaults().host_big_endian);
}

#[test]
fn the_radeon_shows_its_video_overlay_where_the_key_colour_is() {
    let mut r = Rage128::radeon7500();
    r.write(reg::CRTC_H_TOTAL_DISP, 7 << 16, !0);
    r.write(reg::CRTC_V_TOTAL_DISP, 63 << 16, !0);
    r.write(reg::CRTC_PITCH, 8, !0);
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, !0);
    // The picture: the key colour (magenta) in rows 0-31, grey below.
    for y in 0..64usize {
        let c: u32 = if y < 32 { 0x00FF_00FF } else { 0x0080_8080 };
        for x in 0..64 {
            let at = (y * 64 + x) * 4;
            r.vram[at..at + 4].copy_from_slice(&c.to_le_bytes());
        }
    }
    // A 4x2 source at 1 MB: white, black, then a red pair; the second
    // row blue.
    let src = 0x10_0000;
    let (white, black) = ((235, 128, 128), (16, 128, 128));
    let (red, blue) = ((81, 90, 240), (41, 240, 110));
    let rows = [[white, black, red, red], [blue; 4]];
    let packed = |r: &mut Rage128, yuyv: bool| {
        for (y, row) in rows.iter().enumerate() {
            for (k, pair) in row.chunks(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                // A pair shares the second pixel's U and V here (they
                // are the same within each pair but the first).
                let bytes = if yuyv {
                    [a.0, b.1, b.0, b.2]
                } else {
                    [b.1, a.0, b.2, b.0]
                };
                let at = src + y * 16 + k * 4;
                r.vram[at..at + 4].copy_from_slice(&bytes);
            }
        }
    };
    // On the screen at (16, 8), 16 by 8 pixels: four times the source.
    r.write(ov0::Y_X_START, 8 << 16 | (16 + 8), !0);
    r.write(ov0::Y_X_END, 16 << 16 | (32 + 8), !0);
    r.write(ov0::P1_X_START_END, 3, !0);
    r.write(ov0::V_INC, (1 << 20) / 4, !0);
    r.write(ov0::VID_BUF0_BASE_ADRS, src as u32, !0);
    r.write(ov0::VID_BUF_PITCH0_VALUE, 16, !0);
    r.write(ov0::GRPH_KEY_CLR_LOW, 0x00FF_00FF, !0);
    r.write(ov0::GRPH_KEY_CLR_HIGH, 0x00FF_00FF, !0);
    r.write(ov0::KEY_CNTL, 4 << 4, !0);
    let near = |p: u32, want: u32| {
        (0..3).all(|k| ((p >> (8 * k) & 0xFF) as i32 - (want >> (8 * k) & 0xFF) as i32).abs() < 6)
    };
    let at = |px: &[u32], x: usize, y: usize| px[y * 64 + x];
    // Off: the picture alone.
    packed(&mut r, true);
    let (_, _, px) = r.frame_xrgb().expect("on");
    assert_eq!(at(&px, 16, 8), 0xFF_00FF);
    for (format, yuyv) in [(11u32, true), (12, false)] {
        packed(&mut r, yuyv);
        r.write(ov0::SCALE_CNTL, ov0::SCALER_ENABLE | format << 8, !0);
        let o = r.overlay().expect("on");
        assert_eq!((o.window, o.source), ((16, 8, 32, 16), (4, 2)));
        let (_, _, px) = r.frame_xrgb().expect("on");
        assert!(near(at(&px, 16, 8), 0xFF_FFFF), "format {format}: white");
        assert!(near(at(&px, 20, 9), 0x00_0000), "format {format}: black");
        assert!(near(at(&px, 24, 8), 0xFF_0000), "format {format}: red");
        assert!(near(at(&px, 31, 11), 0xFF_0000), "format {format}: red");
        assert!(near(at(&px, 16, 12), 0x00_00FF), "format {format}: blue");
        assert_eq!(at(&px, 15, 8), 0xFF_00FF, "left of the window");
        assert_eq!(at(&px, 32, 8), 0xFF_00FF, "right of it");
        assert_eq!(at(&px, 16, 16), 0xFF_00FF, "below it");
    }
    // Planar 4:2:0: the Y plane, then U and V at a quarter the size.
    let (u_at, v_at) = (src + 0x100, src + 0x200);
    for (y, row) in rows.iter().enumerate() {
        for (x, p) in row.iter().enumerate() {
            r.vram[src + y * 16 + x] = p.0;
        }
    }
    // One chroma line for both rows: the first row's.
    for (k, p) in [black, red].iter().enumerate() {
        r.vram[u_at + k] = p.1;
        r.vram[v_at + k] = p.2;
    }
    r.write(ov0::VID_BUF1_BASE_ADRS, u_at as u32 | 1, !0);
    r.write(ov0::VID_BUF2_BASE_ADRS, v_at as u32 | 1, !0);
    r.write(ov0::VID_BUF_PITCH1_VALUE, 8, !0);
    r.write(ov0::SCALE_CNTL, ov0::SCALER_ENABLE | 10 << 8, !0);
    let (_, _, px) = r.frame_xrgb().expect("on");
    assert!(near(at(&px, 16, 8), 0xFF_FFFF), "planar: white");
    assert!(near(at(&px, 24, 8), 0xFF_0000), "planar: red");
    // The window moved over the grey rows: the key is not there.
    r.write(ov0::Y_X_START, 40 << 16 | (16 + 8), !0);
    r.write(ov0::Y_X_END, 48 << 16 | (32 + 8), !0);
    let (_, _, px) = r.frame_xrgb().expect("on");
    assert_eq!(at(&px, 16, 40), 0x80_8080, "no key, no video");
    // With the key's function "always" it shows there too; the cursor
    // is drawn over it.
    r.write(ov0::KEY_CNTL, 1 << 4, !0);
    r.write(reg::CUR_OFFSET, 0x20_0000, !0);
    r.write(reg::CUR_HORZ_VERT_POSN, 16 << 16 | 40, !0);
    r.write(reg::CUR_HORZ_VERT_OFF, 0, !0);
    r.vram[0x20_0000..0x20_0004].copy_from_slice(&0xFF00_FF00u32.to_le_bytes());
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8 | 1 << 16 | 3 << 20, !0);
    let (_, _, px) = r.frame_xrgb().expect("on");
    assert_eq!(at(&px, 16, 40), 0x00_FF00, "the cursor over the video");
    assert!(near(at(&px, 17, 40), 0xFF_FFFF), "the video beside it");
}

/// The Radeon's colour cursor (`CRTC_GEN_CNTL` cursor mode 3) over the
/// picture.
#[test]
fn the_radeon_draws_its_colour_cursor_over_the_picture() {
    let mut r = Rage128::radeon7500();
    let fb_base = (r.reg(radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
    r.write(reg::CRTC_H_TOTAL_DISP, 7 << 16, !0);
    r.write(reg::CRTC_V_TOTAL_DISP, 63 << 16, !0);
    r.write(reg::CRTC_PITCH, 8, !0);
    r.write(radeon::DISPLAY_BASE_ADDR, fb_base + 0x1_0000, !0);
    r.write(reg::CUR_OFFSET, 0x100, !0);
    r.write(reg::CUR_HORZ_VERT_POSN, 2 << 16 | 3, !0);
    r.write(reg::CUR_HORZ_VERT_OFF, 0, !0);
    let cursor = 0x1_0000 + 0x100;
    let mut put = |x: usize, y: usize, argb: u32| {
        let at = cursor + (y * 64 + x) * 4;
        r.vram[at..at + 4].copy_from_slice(&argb.to_le_bytes());
    };
    put(0, 0, 0xFF00_00FF);
    put(1, 0, 0x8040_0000);
    // Clear white, as Mac OS 9's driver writes its cursor's background.
    put(3, 0, 0x00FF_FFFF);
    // The picture's fourth row: grey, under the cursor's pixels.
    let grey = 0x0080_8080u32.to_le_bytes();
    for x in 0..64 {
        let at = 0x1_0000 + (3 * 64 + x) * 4;
        r.vram[at..at + 4].copy_from_slice(&grey);
    }
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8 | 1 << 16 | 3 << 20, !0);
    let (w, _, px) = r.frame_xrgb().expect("on");
    assert_eq!(w, 64);
    assert_eq!(px[3 * 64 + 2], 0x00_00FF, "opaque blue");
    assert_eq!(px[3 * 64 + 3], 0x40_0000 + 0x3F_3F3F, "half over grey");
    assert_eq!(px[3 * 64 + 4], 0x80_8080, "clear");
    assert_eq!(px[3 * 64 + 5], 0x80_8080, "clear white");
    assert_eq!(px[3 * 64 + 1], 0x80_8080, "left of the cursor");
}

/// A saved Radeon comes back as a Radeon once told its chip (the save
/// state has no tag: the G4's bus sets it from the device ID), with
/// its registers, palette, video RAM and mode.
#[test]
fn a_saved_radeon_comes_back_with_its_mode() {
    let mut r = Rage128::radeon7500();
    r.write(reg::CRTC_H_TOTAL_DISP, 127 << 16, !0);
    r.write(reg::CRTC_V_TOTAL_DISP, 767 << 16, !0);
    r.write(reg::CRTC_PITCH, 128, !0);
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | 6 << 8, !0);
    r.write(radeon::SURFACE_CNTL, radeon::NONSURF_AP0_SWP_32BPP, !0);
    r.write(radeon::PALETTE_30_DATA, 0x3FF << 20, !0);
    r.vram[radeon::VRAM_BYTES - 1] = 0x5A;
    let state = postcard::to_stdvec(&r).unwrap();
    let mut back: Rage128 = postcard::from_bytes(&state).unwrap();
    assert!(!back.is_radeon(), "the chip is not in the state");
    back.set_chip(Chip::of_device(radeon::DEVICE));
    assert!(back.is_radeon());
    assert_eq!(back.mode(), r.mode());
    assert_eq!(back.palette[0], [0xFF, 0, 0]);
    assert_eq!(back.vram.len(), radeon::VRAM_BYTES);
    assert_eq!(back.vram[radeon::VRAM_BYTES - 1], 0x5A);
    assert_eq!(back.fb_read(0, 4), r.fb_read(0, 4));
    assert_eq!(back.read(radeon::RBBM_STATUS), 0x40);
    assert_eq!(postcard::to_stdvec(&back).unwrap(), state);
}

/// A board wired otherwise (the PCI Mac card: SCL on pin 2, SDA on
/// pin 1) answers on its own pins and not on the AGP boards'.
#[test]
fn the_edid_is_read_on_the_pins_the_board_wires() {
    let mut r = Rage128::new();
    r.ddc_pins = (2, 1);
    assert_eq!(
        edid_head(&mut r, (2, 1)).as_deref(),
        Some(&crate::ddc::edid()[..8])
    );
    let mut r = Rage128::new();
    r.ddc_pins = (2, 1);
    assert_eq!(edid_head(&mut r, (DDC_SCL, DDC_SDA)), None);
}

/// The DAC's load comparator, as ATI's Mac OS driver tests for a
/// monitor: comparator on, a test colour forced, then the output bit.
#[test]
fn the_dac_comparator_sees_a_monitor_load() {
    let probe = |r: &mut Rage128, colour: u32| {
        r.write(reg::DAC_CMP_COLOUR, colour, !0);
        r.write(reg::DAC_CNTL, DAC_CMP_EN, !0);
        r.read(reg::DAC_CNTL) & DAC_CMP_OUTPUT != 0
    };
    let mut r = Rage128::new();
    assert!(probe(&mut r, 0x00FF_FFFF), "a monitor loads the DAC");
    assert!(!probe(&mut r, 0), "no test colour, no output");
    r.write(reg::DAC_CNTL, 0, !0);
    assert_eq!(r.read(reg::DAC_CNTL) & DAC_CMP_OUTPUT, 0, "comparator off");
    // A monitor with an EDID and no sense links still loads it.
    r.monitor = crate::ddc::Monitor::NONE;
    assert!(probe(&mut r, 0x00FF_FFFF));
    // Nothing plugged in: no sense code, no EDID.
    r.ddc.image.clear();
    assert!(!probe(&mut r, 0x00FF_FFFF), "no monitor");
    // The output bit is the chip's: a write of it is not read back.
    r.write(reg::DAC_CNTL, DAC_CMP_OUTPUT, !0);
    assert_eq!(r.read(reg::DAC_CNTL) & DAC_CMP_OUTPUT, 0);
}

/// The Mac OS driver's dividers for 640x480 at 60 Hz and 1280x1024 at
/// 75 Hz, as captured from the PCI card on the Beige G3.
#[test]
fn the_pixel_clock_comes_from_the_chosen_divider() {
    let mut r = Rage128::new();
    assert_eq!(r.pixel_clock(29_500), None);
    let pll = |r: &mut Rage128, i: usize, v: u32| {
        r.write(reg::CLOCK_CNTL_INDEX, 0x80 | i as u32, !0);
        r.write(reg::CLOCK_CNTL_DATA, v, !0);
    };
    pll(&mut r, pll::PPLL_REF_DIV, 59);
    pll(&mut r, pll::PPLL_DIV_0 + 3, 0x3_8192 & 0x7_07FF);
    r.write(reg::CLOCK_CNTL_INDEX, 3 << 8, !0);
    assert_eq!(r.pixel_clock(29_500), Some(25_125));
    pll(&mut r, pll::PPLL_DIV_0 + 3, 0x810E);
    r.write(reg::CLOCK_CNTL_INDEX, 3 << 8, !0);
    assert_eq!(r.pixel_clock(29_500), Some(135_000));
}

/// A 4x2 mode at `pix` (`CRTC_PIX_WIDTH`) with the frame at 0.
fn tiny(pix: u32, pitch_px: u32) -> Rage128 {
    let mut r = Rage128::new();
    r.write(reg::CRTC_H_TOTAL_DISP, 0 << 16, 0xFFFF_FFFF); // 8 wide
    r.write(reg::CRTC_V_TOTAL_DISP, 1 << 16, 0xFFFF_FFFF); // 2 high
    r.write(reg::CRTC_PITCH, pitch_px / 8, 0xFFFF_FFFF);
    r.write(reg::CRTC_GEN_CNTL, 1 << 25 | pix << 8, 0xFFFF_FFFF);
    r
}

#[test]
fn word_accesses_match_byte_accesses_in_every_aperture_mode() {
    for cntl in [0x0, 0x1, 0x2, 0x4, 0x8, 0x9, 0x6] {
        let mut words = Rage128::new();
        let mut bytes = Rage128::new();
        for r in [&mut words, &mut bytes] {
            r.write(reg::CONFIG_CNTL, cntl, 0xFFFF_FFFF);
        }
        let last = VRAM_BYTES as u32 - 4;
        for (k, o) in [
            0,
            4,
            0x0001_2340,
            last,
            APERTURE,
            APERTURE + 0x88,
            APERTURE + last,
        ]
        .into_iter()
        .enumerate()
        {
            let v = 0x1122_3344u32.wrapping_mul(k as u32 + 1);
            words.fb_write(o, v, 4);
            for (i, b) in v.to_be_bytes().into_iter().enumerate() {
                bytes.fb_write(o + i as u32, u32::from(b), 1);
            }
            assert_eq!(words.fb_read(o, 4), v, "CONFIG_CNTL {cntl:X} at {o:X}");
            let by_bytes = (0..4).fold(0, |a, i| a << 8 | bytes.fb_read(o + i, 1));
            assert_eq!(by_bytes, v);
            // A word read across the boundary of two words takes the
            // byte path and agrees.
            assert_eq!(words.fb_read(o + 1, 4), bytes.fb_read(o + 1, 4));
        }
        assert!(words.vram == bytes.vram, "CONFIG_CNTL {cntl:X}");
        // Past video RAM (the aperture is larger) nothing is kept.
        words.fb_write(VRAM_BYTES as u32, 0x5555_5555, 4);
        assert_eq!(words.fb_read(VRAM_BYTES as u32, 4), 0);
        assert!(words.vram == bytes.vram);
    }
}

#[test]
fn a_reused_buffer_is_resized_and_rows_past_video_ram_are_black() {
    let r = tiny(6, 8);
    let mut buf = vec![0xDEAD; 1000];
    assert_eq!(r.render_xrgb(&mut buf), Some((8, 2)));
    assert_eq!(buf.len(), 16);
    // 24 bits: B, G, R.
    let mut r = tiny(5, 8);
    r.vram[3..6].copy_from_slice(&[0x56, 0x34, 0x12]);
    r.render_xrgb(&mut buf);
    assert_eq!(buf[1], 0x12_3456);
    // The frame placed so its second row starts two pixels before the
    // end of video RAM: those two show, the rest of the row is black.
    let mut r = tiny(6, 8);
    let last = VRAM_BYTES - 8;
    r.write(reg::CRTC_OFFSET, (last - 32) as u32, 0xFFFF_FFFF);
    r.vram[last..last + 4].copy_from_slice(&0x00AB_CDEFu32.to_le_bytes());
    r.vram[last + 4..].copy_from_slice(&0x0012_3456u32.to_le_bytes());
    r.render_xrgb(&mut buf);
    assert_eq!(&buf[8..], [0xAB_CDEF, 0x12_3456, 0, 0, 0, 0, 0, 0]);
    // The 5- and 6-bit expansions reach full white.
    assert_eq!((EXPAND5[31], EXPAND6[63], EXPAND5[16]), (255, 255, 131));
}

#[test]
fn every_depth_renders_through_the_crtc() {
    // 8 bits through the palette.
    let mut r = tiny(2, 16);
    r.palette[5] = [0x12, 0x34, 0x56];
    r.vram[16 + 3] = 5;
    let (w, h, px) = r.frame_xrgb().unwrap();
    assert_eq!((w, h), (8, 2));
    assert_eq!(px[8 + 3], 0x12_3456);
    assert_eq!(r.mode().unwrap().4, 16, "pitch in bytes");
    // 15 bits: 1-5-5-5, little-endian in video RAM (as the chip reads).
    let mut r = tiny(3, 8);
    r.vram[2..4].copy_from_slice(&(0x7C00u16).to_le_bytes()); // red
    assert_eq!(r.mode().unwrap().4, 16);
    assert_eq!(r.frame_xrgb().unwrap().2[1], 0xFF_0000);
    // 16 bits: 5-6-5.
    let mut r = tiny(4, 8);
    r.vram[2..4].copy_from_slice(&(0x07E0u16).to_le_bytes()); // green
    r.vram[4..6].copy_from_slice(&(0x001Fu16).to_le_bytes()); // blue
    let px = r.frame_xrgb().unwrap().2;
    assert_eq!((px[1], px[2]), (0x00_FF00, 0x00_00FF));
    // 32 bits: xRGB.
    let mut r = tiny(6, 8);
    r.vram[32 + 4..32 + 8].copy_from_slice(&0x00AB_CDEFu32.to_le_bytes());
    assert_eq!(r.mode().unwrap().4, 32);
    assert_eq!(r.frame_xrgb().unwrap().2[8 + 1], 0xAB_CDEF);
    // A change of mode is a new picture size.
    r.write(reg::CRTC_H_TOTAL_DISP, 1 << 16, 0xFFFF_FFFF);
    assert_eq!(r.frame_xrgb().unwrap().0, 16);
}

#[test]
fn the_vertical_blank_comes_sixty_times_a_second_and_is_acknowledged() {
    let mut r = tiny(2, 8);
    assert!(!r.irq());
    r.advance(FRAME_CYCLES - 1);
    assert_eq!(r.frames, 0);
    // In the blank near the end of the frame.
    assert_eq!(r.read(reg::CRTC_STATUS) & 2, 2);
    r.advance(1);
    assert_eq!(r.frames, 1);
    assert_eq!(r.read(reg::CRTC_STATUS) & 1, 1, "latched");
    r.write(reg::CRTC_STATUS, 1, 0xFFFF_FFFF);
    assert_eq!(r.read(reg::CRTC_STATUS) & 1, 0);
    // Status without the enable: no interrupt.
    assert_eq!(r.read(reg::GEN_INT_STATUS) & VBLANK_INT, VBLANK_INT);
    assert!(!r.irq());
    r.write(reg::GEN_INT_CNTL, VBLANK_INT, 0xFFFF_FFFF);
    assert!(r.irq());
    r.write(reg::GEN_INT_STATUS, VBLANK_INT, 0xFFFF_FFFF);
    assert!(!r.irq());
    assert_eq!(r.vblank_acks, 1);
    // Writing the bit again with nothing pending is not an acknowledge.
    r.write(reg::GEN_INT_STATUS, VBLANK_INT, 0xFFFF_FFFF);
    assert_eq!(r.vblank_acks, 1);
    r.advance(FRAME_CYCLES * 60);
    assert_eq!(r.frames, 61);
    assert!(r.irq());
    // The scan line counts through the frame.
    r.write(reg::CRTC_V_TOTAL_DISP, 1 << 16 | 99, 0xFFFF_FFFF);
    r.advance(FRAME_CYCLES / 2);
    assert_eq!(r.read(reg::CRTC_VLINE_CRNT_VLINE) >> 16, 50);
}

#[test]
fn the_apertures_are_found_in_config_registers_and_swap_bytes() {
    let mut r = Rage128::new();
    r.bars = (0x9400_0000, 0x9000_0000);
    assert_eq!(r.read(reg::CONFIG_APER_0_BASE), 0x9400_0000);
    assert_eq!(r.read(reg::CONFIG_APER_1_BASE), 0x9600_0000);
    assert_eq!(r.read(reg::CONFIG_APER_SIZE), APERTURE);
    assert_eq!(r.read(reg::CONFIG_REG_1_BASE), 0x9000_0000);
    assert_eq!(r.read(reg::CONFIG_REG_APER_SIZE), REG_FILE);
    // Aperture 0 without swapping: bytes land as written.
    r.fb_write(0x10, 0x1122_3344, 4);
    assert_eq!(r.vram[0x10..0x14], [0x11, 0x22, 0x33, 0x44]);
    // Aperture 1 swapping 16-bit pixels (what the Mac OS driver sets
    // for thousands of colours): a big-endian pixel is stored
    // little-endian, and reads back as written.
    r.write(reg::CONFIG_CNTL, 1 << 2, 0xFFFF_FFFF);
    r.fb_write(APERTURE + 0x20, 0x7C00, 2);
    assert_eq!(r.vram[0x20..0x22], [0x00, 0x7C]);
    assert_eq!(r.fb_read(APERTURE + 0x20, 2), 0x7C00);
    assert_eq!(r.fb_read(0x20, 2), 0x007C, "the same bytes unswapped");
    // 32-bit swapping for millions.
    r.write(reg::CONFIG_CNTL, 2 << 2, 0xFFFF_FFFF);
    r.fb_write(APERTURE + 0x40, 0x00AB_CDEF, 4);
    assert_eq!(r.vram[0x40..0x44], [0xEF, 0xCD, 0xAB, 0x00]);
    // So a 32-bit frame drawn through it shows the right colour.
    let mut t = tiny(6, 8);
    t.write(reg::CONFIG_CNTL, 2 << 2, 0xFFFF_FFFF);
    t.fb_write(APERTURE + 4, 0x0012_3456, 4);
    assert_eq!(t.frame_xrgb().unwrap().2[1], 0x12_3456);
}

#[test]
fn the_hardware_cursor_is_drawn_over_the_picture() {
    // 8x8 at 32 bits, grey.
    let mut r = tiny(6, 8);
    r.write(reg::CRTC_V_TOTAL_DISP, 7 << 16, 0xFFFF_FFFF);
    for p in r.vram[..8 * 8 * 4].chunks_mut(4) {
        p.copy_from_slice(&[0x40, 0x40, 0x40, 0]);
    }
    // Cursor image at 0x1000: row 0 shows CLR0, CLR1, transparent,
    // inverted; every other row transparent.
    r.vram[0x1000..0x1000 + 64 * 16].fill(0);
    for row in 0..64 {
        r.vram[0x1000 + row * 16..0x1000 + row * 16 + 8].fill(0xFF);
    }
    r.vram[0x1000] = 0b0011_1111;
    r.vram[0x1008] = 0b0101_0000;
    r.write(reg::CUR_OFFSET, 0x1000, 0xFFFF_FFFF);
    r.write(reg::CUR_HORZ_VERT_POSN, 2 << 16 | 3, 0xFFFF_FFFF);
    r.write(reg::CUR_CLR0, 0x00FF_FFFF, 0xFFFF_FFFF);
    r.write(reg::CUR_CLR1, 0, 0xFFFF_FFFF);
    let gen = r.reg(reg::CRTC_GEN_CNTL);
    assert_eq!(
        r.frame_xrgb().unwrap().2[3 * 8 + 2],
        0x40_4040,
        "cursor off"
    );
    r.write(reg::CRTC_GEN_CNTL, gen | 1 << 16, 0xFFFF_FFFF);
    let f = r.frame_xrgb().unwrap().2;
    let row: Vec<u32> = (0..8).map(|x| f[3 * 8 + x]).collect();
    assert_eq!(
        row,
        [0x40_4040, 0x40_4040, 0xFF_FFFF, 0, 0x40_4040, 0xBF_BFBF, 0x40_4040, 0x40_4040]
    );
    assert_eq!(f[4 * 8 + 2], 0x40_4040, "transparent below");
    // An offset that is not a whole row (Mac OS X's driver at the top
    // edge) reads from the start of that row, not from the XOR plane.
    r.write(reg::CUR_OFFSET, 0x1008, 0xFFFF_FFFF);
    let f = r.frame_xrgb().unwrap().2;
    let again: Vec<u32> = (0..8).map(|x| f[3 * 8 + x]).collect();
    assert_eq!(again, row);
    assert_eq!(f[4 * 8 + 2], 0x40_4040, "still transparent below");
}

#[test]
fn open_firmwares_imac_edid_gives_way_to_the_monitors() {
    let mut r = Rage128::new();
    let mut ram = vec![0u8; 16 << 20];
    let mut imac = vec![0u8; 128];
    imac[..12].copy_from_slice(&[
        0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x06, 0x10, 0x03, 0x9D,
    ]);
    ram[0x10_0000..0x10_0080].copy_from_slice(&imac); // below the window
    ram[0xF0_0000..0xF0_0080].copy_from_slice(&imac);
    // Ten times a second until the Mac OS driver enables interrupts.
    for _ in 0..6 {
        r.vblank();
    }
    assert!(r.firmware_edid_due());
    assert!(!r.firmware_edid_due(), "not again in the same tenth");
    assert_eq!(r.replace_firmware_edid(&mut ram), 1);
    assert_eq!(ram[0xF0_0000..0xF0_0080], r.ddc.image[..128]);
    assert_eq!(ram[0x10_0008], 0x06, "outside Open Firmware's memory");
    r.write(reg::GEN_INT_CNTL, VBLANK_INT, 0xFFFF_FFFF);
    for _ in 0..6 {
        r.vblank();
    }
    assert!(!r.firmware_edid_due());
}

/// The word-at-a-time search finds the block at every alignment, next
/// to another one, and at the very end of RAM.
#[test]
fn the_edid_search_finds_blocks_at_any_alignment() {
    let r = Rage128::new();
    let mut ram = vec![0u8; 16 << 20];
    let mut imac = vec![0x11u8; 128];
    imac[..12].copy_from_slice(&[
        0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x06, 0x10, 0x03, 0x9D,
    ]);
    let end = ram.len() - 128;
    let places = [0xF0_0000, 0xF0_1001, 0xF0_2002, 0xF0_3003, 0xF0_3083, end];
    for &p in &places {
        ram[p..p + 128].copy_from_slice(&imac);
    }
    // A header with another product is left alone.
    ram[0xF0_4000..0xF0_400C].copy_from_slice(&[
        0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x06, 0x10, 0x03, 0x9E,
    ]);
    assert_eq!(r.replace_firmware_edid(&mut ram), places.len());
    for &p in &places {
        assert_eq!(ram[p..p + 128], r.ddc.image[..128], "block at {p:#X}");
    }
    assert_eq!(ram[0xF0_400B], 0x9E);
}
