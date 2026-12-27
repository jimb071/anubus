use super::*;

/// A colour window port on a 640x480, 8-bit card screen at $D000_0000:
/// the window's top-left is at (100, 50) on the screen.
fn view() -> (PortView, ScreenView) {
    let rect_region = |r: [i16; 4]| {
        Some(vec![
            10u16,
            r[0] as u16,
            r[1] as u16,
            r[2] as u16,
            r[3] as u16,
        ])
    };
    (
        PortView {
            port_version: 0xC000,
            recording_or_procs: 0,
            pn_vis: 0,
            pn_mode: 8,
            base: 0xD000_0000,
            row_bytes: 640,
            pixel_size: 8,
            bounds_top_left: (-50, -100),
            port_rect: [0, 0, 200, 300],
            vis: rect_region([0, 0, 200, 300]),
            clip: rect_region([-32767, -32767, 32767, 32767]),
            pattern: Some([0; 8]),
            fg_pixel: 0xFF,
            bk_pixel: 0,
            pat_align: (0, 0),
            rect: [10, 20, 60, 120],
            cursor_visible: true,
            cursor_rect: [0, 0, 16, 16],
            invert_is_plain: true,
        },
        ScreenView {
            base: 0xD000_0000,
            width: 640,
            height: 480,
            row_bytes: 640,
            bits: 8,
        },
    )
}

use mac_devices::blit::Rect;

#[test]
fn a_rectangle_in_a_screen_port_is_planned_in_screen_coordinates() {
    let (p, s) = view();
    // Local (20,10)-(120,60) in a window at (100,50): screen (120,60), 100x50.
    let want = vec![Rect::new(120, 60, 100, 50)];
    assert_eq!(
        rect_plan(RectOp::Erase, &p, &s),
        Ok(RectPlan::Fill(want.clone(), [0; 8], 0xFF, 0, (0, 0)))
    );
    assert_eq!(
        rect_plan(RectOp::Invert, &p, &s),
        Ok(RectPlan::Invert(want.clone()))
    );
    // The pattern, its colours and its alignment are passed on.
    let mut q = p.clone();
    q.pattern = Some([0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55]);
    q.fg_pixel = 0xFA;
    q.bk_pixel = 0xF5;
    q.pat_align = (7, 5);
    assert_eq!(
        rect_plan(RectOp::Fill, &q, &s),
        Ok(RectPlan::Fill(want, q.pattern.unwrap(), 0xFA, 0xF5, (5, 7)))
    );
    // Clipped by the port rectangle and by the screen edge.
    let mut q = p.clone();
    q.rect = [-10, -10, 500, 900];
    q.vis = Some(vec![10, 0, 0, 1000, 1000]);
    q.port_rect = [0, 0, 1000, 1000];
    assert_eq!(
        rect_plan(RectOp::Paint, &q, &s),
        Ok(RectPlan::Fill(
            vec![Rect::new(100, 50, 540, 430)],
            [0; 8],
            0xFF,
            0,
            (0, 0)
        ))
    );
    // Nothing visible: the call just returns.
    let mut q = p.clone();
    q.rect = [10, 20, 10, 120];
    assert_eq!(rect_plan(RectOp::Erase, &q, &s), Ok(RectPlan::Nothing));
    let mut q = p.clone();
    q.rect = [400, 400, 500, 500];
    assert_eq!(rect_plan(RectOp::Erase, &q, &s), Ok(RectPlan::Nothing));
}

/// Everything that must stay with QuickDraw: offscreen pixel maps (a
/// base address in system RAM), other formats, old-style ports, picture
/// and region recording, custom grafProcs, a hidden pen, other pen
/// modes, colour pixel patterns, bad regions, odd pixel values, the
/// highlight mode, and the cursor (which the machine hides first).
#[test]
fn calls_that_are_not_exact_fall_back_to_quickdraw() {
    let (p, s) = view();
    let case = |edit: &dyn Fn(&mut PortView), op: RectOp| {
        let mut q = p.clone();
        edit(&mut q);
        rect_plan(op, &q, &s)
    };
    use Reject::*;
    // An offscreen GWorld: its pixels are in system RAM, not on the card.
    assert_eq!(
        case(&|q| q.base = 0x0012_3456, RectOp::Erase),
        Err(NotThisScreen)
    );
    assert_eq!(
        case(&|q| q.base = 0xD000_0400, RectOp::Paint),
        Err(NotThisScreen)
    );
    assert_eq!(
        case(&|q| q.base = 0xF900_1000, RectOp::Fill),
        Err(NotThisScreen)
    );
    assert_eq!(
        case(&|q| q.row_bytes = 320, RectOp::Erase),
        Err(NotThisScreen)
    );
    assert_eq!(
        case(&|q| q.pixel_size = 1, RectOp::Erase),
        Err(NotThisScreen)
    );
    assert_eq!(
        case(&|q| q.port_version = 0, RectOp::Erase),
        Err(NotColourPort)
    );
    assert_eq!(
        case(&|q| q.recording_or_procs = 0x1234, RectOp::Erase),
        Err(Recording)
    );
    assert_eq!(case(&|q| q.pn_vis = -1, RectOp::Paint), Err(Recording));
    assert_eq!(case(&|q| q.pn_mode = 10, RectOp::Paint), Err(PenMode));
    // The pen mode only matters to PaintRect.
    assert!(case(&|q| q.pn_mode = 10, RectOp::Erase).is_ok());
    assert_eq!(case(&|q| q.pattern = None, RectOp::Erase), Err(Pattern));
    assert_eq!(case(&|q| q.vis = None, RectOp::Erase), Err(Region));
    assert_eq!(
        case(&|q| q.clip = Some(vec![12, 0, 0, 10, 10, 0]), RectOp::Erase),
        Err(Region)
    );
    assert_eq!(case(&|q| q.fg_pixel = 0x1FF, RectOp::Erase), Err(Colour));
    assert_eq!(
        case(&|q| q.invert_is_plain = false, RectOp::Invert),
        Err(InvertMode)
    );
    // The cursor on the rectangle (screen (120,60)-(220,110)).
    assert_eq!(
        case(&|q| q.cursor_rect = [100, 200, 116, 216], RectOp::Erase),
        Err(Cursor)
    );
    assert!(case(
        &|q| {
            q.cursor_rect = [100, 200, 116, 216];
            q.cursor_visible = false;
        },
        RectOp::Erase
    )
    .is_ok());
    // Inverting stays with QuickDraw in direct colour.
    let deep = ScreenView {
        bits: 32,
        row_bytes: 2560,
        ..s
    };
    let mut q = p.clone();
    q.pixel_size = 32;
    q.row_bytes = 2560;
    q.fg_pixel = 0x00FF_FFFF;
    assert_eq!(rect_plan(RectOp::Invert, &q, &deep), Err(InvertMode));
    assert!(matches!(
        rect_plan(RectOp::Erase, &q, &deep),
        Ok(RectPlan::Fill(..))
    ));
}

/// ScrollRect: one axis, one whole visible rectangle; the pixels that
/// stay move, the strip left behind is erased and becomes the update
/// region in local coordinates.
#[test]
fn scrolls_are_planned_along_one_axis_with_the_vacated_strip() {
    let (mut p, s) = view();
    p.cursor_visible = false;
    // Local (20,10)-(120,60) in a window at (100,50): screen (120,60) 100x50.
    let area = Rect::new(120, 60, 100, 50);
    let pat = ([0; 8], 0xFF, 0, (0, 0));
    // Up by 8: rows 8.. move to the top, the bottom 8 rows are vacated.
    assert_eq!(
        scroll_plan(&p, &s, 0, -8),
        Ok(ScrollPlan {
            from: (120, 68),
            to: Rect::new(120, 60, 100, 42),
            vacated: Rect::new(120, 102, 100, 8),
            pattern: pat,
            update: [52, 20, 60, 120],
        })
    );
    // Down by 8, left by 30, right by 30.
    let down = scroll_plan(&p, &s, 0, 8).unwrap();
    assert_eq!(
        (down.from, down.to),
        ((120, 60), Rect::new(120, 68, 100, 42))
    );
    assert_eq!(
        (down.vacated, down.update),
        (Rect::new(120, 60, 100, 8), [10, 20, 18, 120])
    );
    let left = scroll_plan(&p, &s, -30, 0).unwrap();
    assert_eq!(
        (left.from, left.to),
        ((150, 60), Rect::new(120, 60, 70, 50))
    );
    assert_eq!(
        (left.vacated, left.update),
        (Rect::new(190, 60, 30, 50), [10, 90, 60, 120])
    );
    let right = scroll_plan(&p, &s, 30, 0).unwrap();
    assert_eq!(
        (right.from, right.to),
        ((120, 60), Rect::new(150, 60, 70, 50))
    );
    assert_eq!(right.vacated, Rect::new(120, 60, 30, 50));
    // Further than the area is wide: nothing moves, everything is vacated.
    let far = scroll_plan(&p, &s, 500, 0).unwrap();
    assert!(far.to.is_empty());
    assert_eq!((far.vacated, far.update), (area, [10, 20, 60, 120]));
    // Left to QuickDraw: no movement, a diagonal, an area in pieces (a
    // region with a hole), the cursor on the area, a colour pixel
    // pattern for the background, and everything `rect_plan` refuses.
    assert_eq!(scroll_plan(&p, &s, 0, 0), Err(Reject::Shape));
    assert_eq!(scroll_plan(&p, &s, 3, 4), Err(Reject::Shape));
    let mut q = p.clone();
    q.vis = Some(vec![
        10 + 2 * 17,
        0,
        0,
        200,
        300,
        0,
        0,
        300,
        0x7FFF,
        20,
        40,
        80,
        0x7FFF,
        40,
        40,
        80,
        0x7FFF,
        200,
        0,
        300,
        0x7FFF,
        0x7FFF,
    ]);
    assert_eq!(scroll_plan(&q, &s, 0, -8), Err(Reject::Shape));
    let mut q = p.clone();
    q.cursor_visible = true;
    q.cursor_rect = [100, 200, 116, 216];
    assert_eq!(scroll_plan(&q, &s, 0, -8), Err(Reject::Cursor));
    let mut q = p.clone();
    q.pattern = None;
    assert_eq!(scroll_plan(&q, &s, 0, -8), Err(Reject::Pattern));
    let mut q = p.clone();
    q.base = 0x0012_3456;
    assert_eq!(scroll_plan(&q, &s, 0, -8), Err(Reject::NotThisScreen));
    let mut q = p.clone();
    q.recording_or_procs = 1;
    assert_eq!(scroll_plan(&q, &s, 0, -8), Err(Reject::Recording));
}

/// CopyBits: screen to screen only, into the current port, unscaled,
/// srcCopy, no mask, black on white; clipped by the port's regions.
#[test]
fn copies_are_planned_only_from_screen_to_screen() {
    let (mut p, s) = view();
    p.cursor_visible = false;
    // Black foreground (index 255) on white (0): the view's defaults.
    let bits = BitsView {
        base: 0xD000_0000,
        row_bytes: 640,
        pixel_size: 8,
        bounds_top_left: p.bounds_top_left,
        table: 0x1234,
    };
    // Local (20,10) 100x50 from 30 right and 5 down of it.
    let (src, dst) = ([15, 50, 65, 150], [10, 20, 60, 120]);
    assert_eq!(
        copy_plan(&p, &s, &bits, &bits, src, dst, 0, 0),
        Ok(CopyPlan {
            pieces: vec![Rect::new(120, 60, 100, 50)],
            delta: (-30, -5),
        })
    );
    // A source with another origin (the whole-screen pixel map): its
    // rectangle is in its own coordinates.
    let screen_bits = BitsView {
        bounds_top_left: (0, 0),
        ..bits
    };
    let plan = copy_plan(&p, &s, &screen_bits, &bits, [65, 150, 115, 250], dst, 0, 0).unwrap();
    assert_eq!(plan.delta, (-30, -5));
    // A region with a hole clips the destination into pieces.
    let mut q = p.clone();
    q.vis = Some(vec![
        10 + 2 * 17,
        0,
        0,
        200,
        300,
        0,
        0,
        300,
        0x7FFF,
        20,
        40,
        80,
        0x7FFF,
        40,
        40,
        80,
        0x7FFF,
        200,
        0,
        300,
        0x7FFF,
        0x7FFF,
    ]);
    let holed = copy_plan(&q, &s, &bits, &bits, src, dst, 0, 0).unwrap();
    assert_eq!(holed.pieces.len(), 4);
    assert_eq!(
        holed.pieces.iter().map(|r| r.w * r.h).sum::<i32>(),
        100 * 50 - 40 * 20
    );
    // Left to QuickDraw.
    use Reject::*;
    // A source that hangs off the screen (local (600,10) is x = 700).
    assert_eq!(
        copy_plan(&p, &s, &bits, &bits, [10, 500, 60, 600], dst, 0, 0),
        Err(Shape)
    );
    let off = BitsView {
        base: 0x0012_3456,
        ..bits
    };
    assert_eq!(
        copy_plan(&p, &s, &off, &bits, src, dst, 0, 0),
        Err(NotScreenToScreen),
        "from an offscreen pixel map"
    );
    assert_eq!(
        copy_plan(&p, &s, &bits, &off, src, dst, 0, 0),
        Err(NotScreenToScreen),
        "to an offscreen pixel map"
    );
    let one_bit = BitsView {
        pixel_size: 1,
        row_bytes: 80,
        table: 0,
        ..bits
    };
    assert_eq!(
        copy_plan(&p, &s, &one_bit, &bits, src, dst, 0, 0),
        Err(NotScreenToScreen),
        "another depth"
    );
    let other_table = BitsView {
        table: 0x9999,
        ..bits
    };
    assert_eq!(
        copy_plan(&p, &s, &other_table, &bits, src, dst, 0, 0),
        Err(NotScreenToScreen)
    );
    // The destination is the screen, but not the current port's pixel map.
    assert_eq!(
        copy_plan(&p, &s, &bits, &screen_bits, src, dst, 0, 0),
        Err(NotScreenToScreen)
    );
    assert_eq!(
        copy_plan(&p, &s, &bits, &bits, src, dst, 1, 0),
        Err(Shape),
        "srcOr"
    );
    assert_eq!(
        copy_plan(&p, &s, &bits, &bits, src, dst, 0, 0x4000),
        Err(Shape),
        "a mask region"
    );
    assert_eq!(
        copy_plan(&p, &s, &bits, &bits, [15, 50, 65, 250], dst, 0, 0),
        Err(Shape),
        "scaling"
    );
    let mut q = p.clone();
    q.fg_pixel = 5;
    assert_eq!(
        copy_plan(&q, &s, &bits, &bits, src, dst, 0, 0),
        Err(Shape),
        "a colour that tints"
    );
    // The cursor on the source or on the destination.
    for cursor in [[100, 200, 116, 216], [70, 155, 86, 171]] {
        let mut q = p.clone();
        q.cursor_visible = true;
        q.cursor_rect = cursor;
        assert_eq!(
            copy_plan(&q, &s, &bits, &bits, src, dst, 0, 0),
            Err(Cursor),
            "{cursor:?}"
        );
    }
    // Direct colour: black is 0, white all ones.
    let deep = ScreenView {
        bits: 32,
        row_bytes: 2560,
        ..s
    };
    let bits32 = BitsView {
        row_bytes: 2560,
        pixel_size: 32,
        ..bits
    };
    let mut q = p.clone();
    q.row_bytes = 2560;
    q.pixel_size = 32;
    assert_eq!(
        copy_plan(&q, &deep, &bits32, &bits32, src, dst, 0, 0),
        Err(Shape)
    );
    q.fg_pixel = 0;
    q.bk_pixel = 0x00FF_FFFF;
    assert!(copy_plan(&q, &deep, &bits32, &bits32, src, dst, 0, 0).is_ok());
}

#[test]
fn regions_become_rectangles() {
    // A plain rectangle and an empty one.
    assert_eq!(
        region_rects(&[10, 5, 6, 25, 46]),
        Some(vec![Rect::new(6, 5, 40, 20)])
    );
    assert_eq!(region_rects(&[10, 0, 0, 0, 0]), Some(vec![]));
    // An L: columns 0-30 for rows 0-10, then columns 0-10 for rows 10-20.
    let l: Vec<u16> = vec![
        10 + 2 * 13,
        0,
        0,
        20,
        30, // size, bounding box
        0,
        0,
        30,
        0x7FFF, // row 0: on from 0 to 30
        10,
        10,
        30,
        0x7FFF, // row 10: 10..30 flips off
        20,
        0,
        10,
        0x7FFF, // row 20: 0..10 flips off
        0x7FFF,
    ];
    assert_eq!(
        region_rects(&l),
        Some(vec![Rect::new(0, 0, 30, 10), Rect::new(0, 10, 10, 10)])
    );
    // A frame with a hole: 0..40 square with 10..30 cut out.
    let ring: Vec<u16> = vec![
        10 + 2 * 17,
        0,
        0,
        40,
        40,
        0,
        0,
        40,
        0x7FFF,
        10,
        10,
        30,
        0x7FFF,
        30,
        10,
        30,
        0x7FFF,
        40,
        0,
        40,
        0x7FFF,
        0x7FFF,
    ];
    assert_eq!(
        region_rects(&ring),
        Some(vec![
            Rect::new(0, 0, 40, 10),
            Rect::new(0, 10, 10, 20),
            Rect::new(30, 10, 10, 20),
            Rect::new(0, 30, 40, 10),
        ])
    );
    // A fill clipped by that ring leaves the hole alone.
    let (mut p, s) = view();
    p.bounds_top_left = (0, 0);
    p.port_rect = [0, 0, 480, 640];
    p.vis = Some(ring.clone());
    p.rect = [5, 5, 35, 35];
    p.cursor_visible = false;
    let Ok(RectPlan::Fill(pieces, ..)) = rect_plan(RectOp::Erase, &p, &s) else {
        panic!("a fill");
    };
    assert_eq!(
        pieces,
        vec![
            Rect::new(5, 5, 30, 5),
            Rect::new(5, 10, 5, 20),
            Rect::new(30, 10, 5, 20),
            Rect::new(5, 30, 30, 5),
        ]
    );
    // Malformed records are refused.
    assert_eq!(region_rects(&[]), None);
    assert_eq!(region_rects(&[8, 0, 0, 1, 1]), None);
    assert_eq!(region_rects(&[20, 0, 0, 9, 9, 0, 0, 9]), None, "truncated");
    assert_eq!(
        region_rects(&[10 + 2 * 5, 0, 0, 9, 9, 0, 0, 9, 0x7FFF, 0x7FFF]),
        None,
        "edges left open"
    );
    assert_eq!(
        region_rects(&[
            10 + 2 * 9,
            0,
            0,
            9,
            9,
            5,
            0,
            9,
            0x7FFF,
            5,
            0,
            9,
            0x7FFF,
            0x7FFF
        ]),
        None,
        "rows out of order"
    );
}

fn machine() -> Quadra700 {
    // A 1 MB ROM that loops: NOP; BRA.S -4.
    let mut rom = vec![0u8; 0x10_0000];
    rom[0..4].copy_from_slice(&0x0000_2000u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x0000_0100u32.to_be_bytes());
    rom[0x100..0x104].copy_from_slice(&[0x4E, 0x71, 0x60, 0xFC]);
    Quadra700::new(rom, 4 << 20)
}

#[test]
fn a_saved_state_restores_cpu_ram_video_palette_and_devices() {
    let mut m = machine();
    for _ in 0..3 {
        m.step_frame();
    }
    m.bus.ram[0x1234] = 0xAB;
    m.cpu.d[3] = 0xCAFE_F00D;
    m.bus.dafb.vram[0x500] = 0x7E;
    m.bus.dafb.write32(0x220, 0x18); // 8 bits
    m.bus.dafb.write8(0x200, 9);
    for v in [1u8, 2, 3] {
        m.bus.dafb.write8(0x210, v);
    }
    m.bus.esp.write(3, 0x03, &mut m.bus.scsi); // reset the bus: an interrupt waits
    m.bus.scsi.attach_disk(0, vec![5u8; 8192]);
    let state = m.save_state();
    let picture_before = {
        let f = m.color_frame().expect("frame");
        let mut px = Vec::new();
        f.to_xrgb(&mut px);
        px
    };
    // Change everything, then bring it back.
    m.bus.ram[0x1234] = 0;
    m.cpu.d[3] = 1;
    m.bus.dafb.vram[0x500] = 0;
    m.bus.dafb.write32(0x220, 0);
    m.bus.dafb.write8(0x200, 9);
    for v in [9u8, 9, 9] {
        m.bus.dafb.write8(0x210, v);
    }
    m.bus.esp.read(5);
    m.bus.scsi.attach_disk(0, vec![0u8; 512]);
    m.step_frame();
    m.load_state(&state).expect("loads");
    assert_eq!(m.bus.ram[0x1234], 0xAB);
    assert_eq!(m.cpu.d[3], 0xCAFE_F00D);
    assert_eq!(m.bus.dafb.vram[0x500], 0x7E);
    assert_eq!(m.bus.dafb.palette[9], [1, 2, 3]);
    assert!(m.bus.esp.irq(), "the pending 53C96 interrupt came back");
    assert_eq!(m.bus.scsi.disk().map(<[u8]>::len), Some(8192));
    let f = m.color_frame().expect("frame");
    let mut px = Vec::new();
    f.to_xrgb(&mut px);
    assert_eq!(px, picture_before, "the same picture");
    assert_eq!(m.save_state(), state, "and the same state again");
}

fn machine900() -> Quadra700 {
    let rom = machine().bus.rom.clone();
    Quadra700::new_quadra900(rom, 8 << 20)
}

/// The Quadra 900's I/O block next to the Quadra 700's: VIA1's port A
/// identifies the machine to the ROM's decoder ($D1 against $C1), the IOPs
/// replace the SCC and the SWIM, a second 53C96 sits at $F402, and NuBus
/// slots $A-$E answer (the 700 has $D-$E).
#[test]
fn the_quadra_900_decodes_its_own_io_block_and_identifies_itself() {
    use mac_cpu_68k::Bus;
    let mut q9 = machine900();
    let mut q7 = machine();
    assert!(q9.is_quadra900() && !q7.is_quadra900());
    // VIA1 register 15 (port A without handshake), all inputs.
    assert_eq!(q9.bus.read8(0x50F0_1E00), 0xD1);
    assert_eq!(q7.bus.read8(0x50F0_1E00), 0xC1);
    // The IOPs' host registers: address, control, data.
    for (base, iop) in [(0x50F0_C000u32, 0), (0x50F1_E000, 1)] {
        q9.bus.write8(base + 4, 0x32);
        q9.bus.write8(base + 1, 0x12);
        q9.bus.write8(base + 2, 0x34);
        q9.bus.write8(base + 8, 0x5A);
        let iop = if iop == 0 {
            &q9.bus.iop_scc
        } else {
            &q9.bus.iop_swim
        };
        assert_eq!(iop.ram_byte(0x1234), 0x5A, "IOP at {base:08X}");
        assert_eq!(iop.control(), 0x02, "auto-increment on, not running");
    }
    // The same addresses on the 700 are the SCC and the SWIM.
    q7.bus.write8(0x50F1_E000 + 4, 0x32);
    assert_eq!(q7.bus.iop_swim.control(), 0);
    // Two 53C96 chips: a byte in the FIFO of the one at $F402 (register 2,
    // registers 16 bytes apart) shows in its FIFO flags (register 7) only.
    q9.bus.write8(0x50F0_F422, 0x55);
    assert_eq!(q9.bus.read8(0x50F0_F472) & 0x1F, 1, "second chip");
    assert_eq!(q9.bus.read8(0x50F0_F070) & 0x1F, 0, "first chip");
    assert!(q9.bus.esp_ext.commands == 0 && q9.bus.esp.commands == 0);
    // NuBus: an empty slot $A reads as ones on the 900, faults on the 700;
    // DAFB's video RAM answers on both.
    let errors = q9.bus.bus_errors;
    assert_eq!(q9.bus.read8(0xFA00_0000), 0xFF);
    assert_eq!(q9.bus.bus_errors, errors);
    let errors = q7.bus.bus_errors;
    q7.bus.read8(0xFA00_0000);
    assert_eq!(q7.bus.bus_errors, errors + 1);
    q9.bus.write8(0xF900_0010, 0x77);
    assert_eq!(q9.bus.peek8(0xF900_0010), Some(0x77), "DAFB video RAM");
}

/// The Quadra 900's own devices go into a saved state and come back: both
/// IOPs (RAM, control, messages waiting), the SWIM IOP's firmware model,
/// Egret's one-second mode, the second 53C96 and the power state.
#[test]
fn a_quadra_900_state_keeps_its_iops_egret_and_second_scsi_chip() {
    let mut m = machine900();
    m.step_frame();
    m.bus.iop_swim.write(4, 0x32);
    m.bus.iop_swim.write(4, 0x36);
    m.bus.iop_swim.set_ram_byte(0x0400, 0xA5);
    m.bus.iop_swim.post(3, &[0x40, 2, 0x2C, 0, 0]);
    m.bus.iop_scc.set_ram_byte(0x7FEE, 0xA9);
    m.bus.swim_fw.autopoll_map = 0x000C;
    m.bus.swim_fw.polling = true;
    m.bus.egret.one_second_mode = 3;
    m.bus.esp_ext.write(2, 0x66, &mut m.bus.scsi_ext);
    let state = m.save_state();
    let mut back = machine900();
    back.load_state(&state).expect("loads");
    assert!(back.is_quadra900());
    assert!(back.bus.iop_swim.running());
    assert_eq!(back.bus.iop_swim.ram_byte(0x0400), 0xA5);
    assert_eq!(
        back.bus.iop_swim.ram_byte(0x0303),
        1,
        "the ADB message waits"
    );
    assert_eq!(back.bus.iop_scc.ram_byte(0x7FEE), 0xA9);
    assert_eq!(back.bus.swim_fw.autopoll_map, 0x000C);
    assert!(back.bus.swim_fw.polling);
    assert_eq!(back.bus.egret.one_second_mode, 3);
    assert_eq!(back.bus.esp_ext.read(7) & 0x1F, 1, "the second chip's FIFO");
    assert_eq!(back.save_state(), state);
    // The Quadra 700 has the same ROM, and stays a Quadra 700.
    let mut q700 = machine();
    let e = q700.load_state(&state).unwrap_err();
    assert!(
        e.contains("a Quadra 900") && e.contains("a Quadra 700"),
        "{e}"
    );
    assert!(!q700.is_quadra900());
    // A machine switched off stays off.
    m.powered_off = true;
    let off = m.save_state();
    back.load_state(&off).expect("loads");
    assert!(back.powered_off);
    let pc = back.cpu.pc;
    back.step_frame();
    assert_eq!(back.cpu.pc, pc, "nothing runs");
}

#[test]
fn a_state_from_another_rom_or_a_damaged_one_is_refused() {
    let mut m = machine();
    let state = m.save_state();
    let mut other = machine();
    other.bus.rom[0x200] = 0x55;
    assert!(other
        .load_state(&state)
        .unwrap_err()
        .contains("different ROM"));
    assert!(m.load_state(b"nonsense").is_err());
    let mut bad = state.clone();
    bad.truncate(bad.len() - 20);
    assert!(m.load_state(&bad).is_err());
    assert!(m.load_state(&state).is_ok());
}

/// Convert the machine's colour frame to 0x00RRGGBB words.
fn frame_words(m: &Quadra700) -> Vec<u32> {
    let mut out = Vec::new();
    m.color_frame().expect("a frame").to_xrgb(&mut out);
    out
}

#[test]
fn color_frame_decodes_every_depth_from_the_2_mb_vram_through_the_bus() {
    use mac_core::colorfb::Depth;
    let mut m = machine();
    assert_eq!(m.bus.dafb.vram.len(), 2 << 20);
    // The VRAM window reaches the whole 2 MB.
    m.bus.write8(DAFB_VRAM + 0x1F_FFFF, 0x5A);
    assert_eq!(m.bus.dafb.vram[0x1F_FFFF], 0x5A);
    assert_eq!(m.bus.read8(DAFB_VRAM + 0x1F_FFFF), 0x5A);
    // Palette entries $FE and $F0 (the low-depth lookups) and 5.
    for (idx, rgb) in [(5u32, [1u32, 2, 3]), (0xF0, [9, 8, 7]), (0xFE, [4, 5, 6])] {
        m.bus.write32(DAFB_REGS + 0x200, idx);
        for c in rgb {
            m.bus.write32(DAFB_REGS + 0x210, c);
        }
    }
    // Indexed: 8, 4, 2 and 1 bits per pixel (mode register, stride, pixels).
    for (mode, stride, depth, vram, want) in [
        (
            0x18u32,
            160u32,
            Depth::Bpp8,
            [5u8, 0xF0],
            [0x010203u32, 0x090807],
        ),
        (0x10, 80, Depth::Bpp4, [0x0F, 0], [0x090807, 0xFF_FF_FF]),
        (
            0x08,
            40,
            Depth::Bpp2,
            [0b10_00_00_00, 0],
            [0x040506, 0x090807],
        ),
        (0x00, 20, Depth::Bpp1, [0b0100_0000, 0], [0x040506, 0]),
    ] {
        m.bus.write32(DAFB_REGS + 0x220, mode);
        m.bus.write32(DAFB_REGS + 0x08, stride);
        m.bus.write8(DAFB_VRAM, vram[0]);
        m.bus.write8(DAFB_VRAM + 1, vram[1]);
        assert_eq!(m.color_frame().unwrap().depth, depth);
        let f = frame_words(&m);
        assert_eq!(f[0], want[0], "{depth:?} pixel 0");
        if depth == Depth::Bpp8 {
            assert_eq!(f[1], want[1], "{depth:?} pixel 1");
        }
    }
    // Direct colour: 16 bits (1-5-5-5) and 24 bits (00RRGGBB), palette bypassed.
    m.bus.write32(DAFB_REGS + 0x220, 0x04);
    m.bus.write32(DAFB_REGS + 0x08, 320);
    for (i, b) in [0x7Cu8, 0x00, 0x03, 0xE0, 0x00, 0x1F].iter().enumerate() {
        m.bus.write8(DAFB_VRAM + i as u32, *b);
    }
    assert_eq!(m.color_frame().unwrap().depth, Depth::Bpp16);
    assert_eq!(&frame_words(&m)[..3], &[0xFF0000, 0x00FF00, 0x0000FF]);
    m.bus.write32(DAFB_REGS + 0x220, 0x1C);
    m.bus.write32(DAFB_REGS + 0x08, 640);
    for (i, b) in [0u8, 0x12, 0x34, 0x56].iter().enumerate() {
        m.bus.write8(DAFB_VRAM + i as u32, *b);
    }
    // The last row of a 24-bit frame lies at 479 * 2560 = 1.2 MB, past the old 1 MB.
    for (i, b) in [0u8, 0xAA, 0xBB, 0xCC].iter().enumerate() {
        m.bus.write8(DAFB_VRAM + 479 * 2560 + i as u32, *b);
    }
    assert_eq!(m.color_frame().unwrap().depth, Depth::Bpp24);
    let f = frame_words(&m);
    assert_eq!((f[0], f[479 * 640]), (0x123456, 0xAABBCC));
}

#[test]
fn the_frontend_calls_work_and_floppies_are_mounted_and_refused() {
    let mut m = machine();
    assert_eq!(m.screen_size(), (640, 480));
    assert!(m.floppy_data(1).is_none() && m.take_ejected(1).is_none());
    // 400K, 800K and 1.44 MB disks mount; anything larger is refused.
    assert!(m.mount_floppy(vec![0; 400 * 1024], false));
    assert_eq!(m.floppy_data(1).map(<[u8]>::len), Some(400 * 1024));
    assert!(m.mount_floppy(vec![0; 2880 * 512], false));
    assert!(!m.mount_floppy(vec![0; 3000 * 512], false));
    assert!(m.queue_floppy2(vec![0; 800 * 1024]));
    assert!(!m.queue_floppy2(vec![0; 3000 * 512]));
    // Taking a disk out hands its bytes back for write-back.
    m.force_eject(1);
    assert!(m.floppy_data(1).is_none());
    assert_eq!(m.take_ejected(1).map(|d| d.len()), Some(2880 * 512));
    assert!(m.take_ejected(1).is_none());
    // A swap into an empty drive inserts at once.
    assert!(m.swap_floppy(2, vec![0; 800 * 1024]));
    assert_eq!(m.floppy_data(2).map(<[u8]>::len), Some(800 * 1024));
    let mut pram = [0u8; 256];
    pram[3] = 9;
    m.set_pram(&pram);
    assert_eq!(m.pram()[3], 9);
    m.set_clock_unix(0);
    assert_eq!(m.bus.rtc.seconds, 2_082_844_800);
    assert!(!m.finder_running());
    m.bus.ram[0x910..0x917].copy_from_slice(b"\x06Finder");
    assert!(m.finder_running());
}
