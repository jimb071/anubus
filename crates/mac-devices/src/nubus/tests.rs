use super::*;

#[test]
fn an_ultrawide_mode_needs_its_vram_and_survives_a_state_round_trip() {
    let mut small = VideoCard::new(4096);
    assert!(!small.set_mode(5120, 1440, Depth::Bpp8));
    let mut c = VideoCard::new(32 * 1024);
    assert!(c.set_mode(5120, 1440, Depth::Bpp8));
    assert!(c.set_mode(3440, 1440, Depth::Bpp24));
    let back = VideoCard::from_state(&c.state_bytes()).expect("state");
    assert_eq!((back.size(), back.depth()), ((3440, 1440), Depth::Bpp24));
    // Direct colour stops at 4096 pixels (thousands) and 3440 (millions):
    // System 7 does not start on wider screens in those depths.
    assert!(!c.set_mode(5120, 1440, Depth::Bpp16));
    assert!(!c.set_mode(5120, 1440, Depth::Bpp24));
    assert!(c.set_mode(3440, 1440, Depth::Bpp16));
}

/// A debugger's peek sees the card's memory and its Declaration ROM but
/// not its registers: the VBL flag a read would clear stays set, and the
/// CLUT read position does not move.
#[test]
fn a_peek_reads_memory_and_leaves_registers_alone() {
    let mut slots = NubusSlots::new();
    let mut card = VideoCard::new(1024);
    card.vram[0x40] = 0x5C;
    assert!(slots.install(0xC, Box::new(card)));
    slots.vblank();
    assert_eq!(slots.peek8(0xC000_0040), Some(0x5C), "super slot");
    assert_eq!(slots.peek8(0xFC00_0040), Some(0x5C), "standard slot");
    let top = slots.peek8(0xFCFF_FFFC);
    assert!(top.is_some(), "the Declaration ROM's last byte");
    for r in [vreg::VBL, vreg::CLUT_DATA, vreg::CLUT_INDEX] {
        assert_eq!(slots.peek8(0xFC00_0000 | r), None, "register {r:X}");
    }
    assert_eq!(slots.peek8(0xFD00_0000), None, "an empty slot");
    // The flag is still there for the guest's own read, which clears it.
    assert_eq!(slots.read8(0xFC00_0000 | vreg::VBL), Some(1));
    assert_eq!(slots.read8(0xFC00_0000 | vreg::VBL), Some(0));
}

#[test]
fn addresses_decode_into_standard_and_super_slots() {
    assert_eq!(decode(0xF900_0000), Some((9, Space::Standard, 0)));
    assert_eq!(decode(0xFEFF_FFFF), Some((0xE, Space::Standard, 0xFF_FFFF)));
    assert_eq!(decode(0x9000_0000), Some((9, Space::Super, 0)));
    assert_eq!(decode(0xEFFF_FFFF), Some((0xE, Space::Super, 0x0FFF_FFFF)));
    assert_eq!(decode(0xF800_0000), None, "slot 8 does not exist");
    assert_eq!(decode(0xFF00_0000), None);
    assert_eq!(decode(0x8FFF_FFFF), None);
    assert_eq!(decode(0x0000_1000), None);
    assert_eq!(
        (standard_base(0xB), super_base(0xB)),
        (0xFB00_0000, 0xB000_0000)
    );
}

#[test]
fn the_declaration_rom_validates_and_names_its_resources() {
    let card = VideoCard::new(1024);
    let r = parse_rom(card.rom()).expect("valid ROM");
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].id, 1);
    assert_eq!(r[0].kind, Some((1, 0, 0, 0)), "board");
    assert_eq!(r[0].name.as_deref(), Some("Anubus Virtual Display"));
    assert_eq!(r[1].id, 0x80);
    assert_eq!(
        r[1].kind,
        Some((3, 1, 1, 0x0200)),
        "display, video, QuickDraw"
    );
    assert_eq!(r[1].name.as_deref(), Some("Display_Video_Anubus_GFX"));
    // 640x480 in 1 MB: 1, 2, 4, 8, 16 bit (not 32).
    let at = |r: &[SRsrc], res: (u16, u16)| -> Vec<u16> {
        r[1].modes
            .iter()
            .filter(|m| (m.0, m.1) == res)
            .map(|m| m.2)
            .collect()
    };
    assert_eq!(at(&r, (640, 480)), [1, 2, 4, 8, 16]);
    // Smaller screens fit 32-bit pixels (24-bit colour) too; 1024x768 only to 8 bits.
    assert_eq!(at(&r, (512, 384)), [1, 2, 4, 8, 16, 32]);
    assert_eq!(at(&r, (1024, 768)), [1, 2, 4, 8]);
    // A 2 MB card adds 32-bit pixels at 640x480 and 16 bits at 1024x768.
    let big = VideoCard::new(2048);
    let r = parse_rom(big.rom()).unwrap();
    assert_eq!(at(&r, (640, 480)).last(), Some(&32));
    assert_eq!(at(&r, (1024, 768)), [1, 2, 4, 8, 16]);
}

/// The SE/30's built-in video: one 512x342 1-bit mode, named for the
/// SE/30, without `f32BitMode` (the `97221136` ROM's Slot Manager), and
/// a frame at `$FE00_8040` (`$E0_8040` in 24-bit mode) or, with the
/// alternate buffer shown, from `$FE00_0040`.
#[test]
fn the_se30_video_is_one_1_bit_screen_in_the_standard_space() {
    let card = VideoCard::se30();
    assert!(card.is_se30() && card.is_in_standard_space());
    let r = parse_rom(card.rom()).expect("valid ROM");
    assert_eq!(r[0].name.as_deref(), Some(SE30_BOARD_NAME));
    let video = r.iter().find(|s| s.id == 0x80).expect("video sResource");
    assert_eq!(video.modes, [(512, 342, 1)]);
    assert_eq!(video.flags.map(|f| f & 4), Some(0), "no f32BitMode");
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xE, Box::new(card)));
    assert_eq!(
        slots.read(0xFE00_0000 | vreg::FRAME_BASE, 4),
        Some(0xFE00_8040)
    );
    assert_eq!(
        slots.read(0xFE00_0000 | vreg::FRAME_BASE_24, 4),
        Some(0x00E0_8040)
    );
    assert!(slots.write8(0xFE00_8040, 0xF0));
    assert!(slots.write8(0xFE00_0040, 0x0F));
    let c = slots.video_card_mut().unwrap();
    assert_eq!(c.color_frame().unwrap().vram[0], 0xF0);
    c.set_alt_page(true);
    assert_eq!(c.color_frame().unwrap().vram[0], 0x0F);
    let back = VideoCard::from_state(&c.state_bytes()).expect("state");
    assert!(back.is_se30());
    assert_eq!(back.kind(), SE30_VIDEO_KIND);
    assert_eq!(
        back.color_frame().unwrap().vram[0],
        0x0F,
        "the alternate buffer"
    );
}

/// A card for the IIx and IIcx: the frame at the start of the standard
/// space, the driver told so through the frame-base registers, no
/// `f32BitMode`, and only the modes that fit below the registers.
#[test]
fn a_card_in_the_standard_space_has_its_frame_below_its_registers() {
    let flags = |c: &VideoCard| parse_rom(c.rom()).unwrap()[1].flags.unwrap_or(0);
    let normal = VideoCard::new(2048);
    assert_eq!(flags(&normal) & 4, 4, "f32BitMode");
    let std = VideoCard::new(2048).in_standard_space();
    assert_eq!(flags(&std) & 4, 0);
    for m in &parse_rom(std.rom()).unwrap()[1].modes {
        let row = (usize::from(m.0) * usize::from(m.2)).div_ceil(8);
        assert!(row * usize::from(m.1) <= vreg::BASE as usize, "{m:?}");
    }
    let mut slots = NubusSlots::new();
    assert!(slots.install(0x9, Box::new(std)));
    assert!(slots.install(0xC, Box::new(normal)));
    assert_eq!(
        slots.read(0xF900_0000 | vreg::FRAME_BASE, 4),
        Some(0xF900_0000)
    );
    assert_eq!(
        slots.read(0xF900_0000 | vreg::FRAME_BASE_24, 4),
        Some(0x0090_0000)
    );
    assert_eq!(
        slots.read(0xFC00_0000 | vreg::FRAME_BASE, 4),
        Some(0xC000_0000)
    );
}

#[test]
fn corruption_is_detected() {
    let card = VideoCard::new(1024);
    let mut rom = card.rom().to_vec();
    rom[5] ^= 1;
    assert_eq!(parse_rom(&rom), Err(RomError::BadCrc));
    let mut rom = card.rom().to_vec();
    let n = rom.len();
    rom[n - 4] ^= 0xFF; // inside the test pattern
    assert_eq!(parse_rom(&rom), Err(RomError::BadPattern));
    let rom = card.rom()[..card.rom().len() - 4].to_vec();
    assert!(parse_rom(&rom).is_err());
    assert_eq!(parse_rom(&[0; 8]), Err(RomError::TooShort));
    let rom = [card.rom(), &[0u8; 4]].concat();
    assert!(matches!(
        parse_rom(&rom),
        Err(RomError::BadPattern | RomError::BadLength)
    ));
}

#[test]
fn the_slot_exposes_the_rom_in_byte_lane_0_at_the_top_of_the_space() {
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xB, Box::new(VideoCard::new(1024))));
    assert!(!slots.install(0x8, Box::new(VideoCard::new(1024))));
    let top = standard_base(0xB) + 0x00FF_FFFC;
    // The last byte is the byte-lane value, the one before (4 below) the flags.
    assert_eq!(slots.read8(top), Some(BYTE_LANES_0));
    assert_eq!(slots.read8(top - 4), Some(0x00));
    // The test pattern, read the way the Slot Manager does (stride 4).
    let pat: Vec<u8> = (2..=5)
        .rev()
        .map(|k| slots.read8(top - 4 * k).unwrap())
        .collect();
    assert_eq!(pat, TEST_PATTERN.to_be_bytes());
    // Reassemble the whole ROM through the bus and validate it.
    let len = {
        let mut fb_len_at = |k: u32| slots.read8(top - 4 * k).unwrap();
        // Length field: bytes 16..12 from the end of the format block.
        u32::from_be_bytes([fb_len_at(15), fb_len_at(14), fb_len_at(13), fb_len_at(12)])
    };
    let rom: Vec<u8> = (0..len)
        .rev()
        .map(|k| slots.read8(top - 4 * k).unwrap())
        .collect();
    assert_eq!(rom, slots.card(0xB).unwrap().rom());
    assert!(parse_rom(&rom).is_ok());
    // The other lanes of the same long word answer with nothing.
    assert_eq!(slots.read8(top + 3), Some(0));
    // An empty slot and unmapped space answer nothing.
    assert_eq!(slots.read8(standard_base(0xC) + 0x00FF_FFFF), None);
    assert_eq!(slots.read8(0x4000_0000), None);
    assert!(slots.remove(0xB).is_some());
    assert!(slots.card(0xB).is_none());
}

#[test]
fn vram_and_the_clut_are_reachable_in_both_spaces() {
    let mut slots = NubusSlots::new();
    slots.install(9, Box::new(VideoCard::new(1024)));
    let std = standard_base(9);
    let sup = super_base(9);
    assert!(slots.write(std + 100, 4, 0x1122_3344));
    assert_eq!(slots.read(std + 100, 4), Some(0x1122_3344));
    assert_eq!(
        slots.read(sup + 102, 2),
        Some(0x3344),
        "super space maps the same VRAM"
    );
    assert!(
        !slots.write(sup + 0x0010_0000, 1, 1),
        "past the VRAM in super space"
    );
    // Standard space repeats its first megabyte.
    assert!(slots.write(std + 0x0010_0000 + 100, 4, 0x5566_7788));
    assert_eq!(slots.read(std + 100, 4), Some(0x5566_7788));
    // Program CLUT entry 7 through the registers.
    assert!(slots.write8(std + vreg::CLUT_INDEX, 7));
    for v in [10, 20, 30] {
        assert!(slots.write8(std + vreg::CLUT_DATA, v));
    }
    assert_eq!(
        slots.read8(std + vreg::CLUT_INDEX),
        Some(8),
        "auto-increment"
    );
    let cf = slots.color_frame().unwrap();
    assert_eq!(cf.clut[7], [10, 20, 30]);
    // Mode registers: a 1 MB card cannot do 24-bit at 1024x768 but 8-bit works.
    assert!(slots.write8(std + vreg::RES, 3));
    assert_eq!(slots.read8(std + vreg::RES), Some(3));
    assert!(!slots.write8(std + vreg::DEPTH, 24));
    assert!(slots.write8(std + vreg::DEPTH, 8));
    assert!(!slots.write8(std + vreg::DEPTH, 5), "not a depth");
    assert!(!slots.write8(std + vreg::RES, 9));
    // Vertical blank flag clears when read.
    assert_eq!(slots.read8(std + vreg::VBL), Some(0));
}

/// A frame of more than 960 KB (640x480 in millions of colours is 1.2 MB)
/// is written through the super slot space and never touches the
/// registers, which sit 960 KB into the slot's 1 MB window. (The frame
/// used to be in that window: pixel data ran over the depth and
/// resolution registers and the picture turned into stripes.)
#[test]
fn a_millions_of_colours_frame_fits_beside_the_registers() {
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xD, Box::new(VideoCard::new(4096))));
    assert!(slots.write8(0xFDD0_0000 + vreg::DEPTH, 24));
    let frame = 640 * 480 * 4;
    assert!(frame > vreg::BASE as usize);
    for i in 0..frame as u32 {
        assert!(slots.write8(super_base(0xD) + i, (i % 251) as u8));
    }
    let card = slots.card(0xD).unwrap();
    let video = card.as_any().downcast_ref::<VideoCard>().unwrap();
    assert_eq!(
        video.size(),
        (640, 480),
        "the resolution register is intact"
    );
    assert_eq!(video.depth(), Depth::Bpp24);
    let f = slots.color_frame().unwrap();
    assert_eq!((f.width, f.height, f.depth), (640, 480, Depth::Bpp24));
    assert!(f.vram[..frame]
        .iter()
        .enumerate()
        .all(|(i, &b)| b == (i % 251) as u8));
    // The modes point QuickDraw there: device base + vpBaseOffset.
    assert_eq!(
        standard_base(0xD).wrapping_add(frame_offset(0xD)),
        0xD000_0000
    );
    assert_eq!(
        standard_base(0xE).wrapping_add(frame_offset(0xE)),
        0xE000_0000
    );
    assert_eq!(frame_offset(0), 0);
}

/// A card with a fixed 5120x1440 screen: its ROM lists that size alone,
/// up to the deepest format the Mac OS starts in at that width (8 bits), the
/// driver's resolution writes do not change it, and its state keeps it.
#[test]
fn a_card_with_a_fixed_ultrawide_screen_lists_only_its_own_depths() {
    use mac_core::colorfb::{native_vram_kb, row_bytes, MAX_ROW_BYTES};
    assert_eq!(native_vram_kb(5120, 1440), 8 * 1024, "256 colours");
    assert_eq!(native_vram_kb(640, 480), 2048);
    assert_eq!(
        native_vram_kb(3440, 1440),
        32 * 1024,
        "24-bit fits a row here"
    );
    let kb = native_vram_kb(5120, 1440) as usize;
    let mut card = VideoCard::with_resolution(kb, 5120, 1440).expect("card");
    assert_eq!((card.size(), card.depth()), ((5120, 1440), Depth::Bpp1));
    assert_eq!(card.native(), Some((5120, 1440)));
    assert!(row_bytes(5120, Depth::Bpp16) < MAX_ROW_BYTES);
    assert!(row_bytes(5120, Depth::Bpp24) >= MAX_ROW_BYTES);
    assert!(card.set_mode(5120, 1440, Depth::Bpp8));
    assert!(
        !card.set_mode(5120, 1440, Depth::Bpp16),
        "System 7 does not start in thousands of colours at this width"
    );
    assert!(
        !card.set_mode(5120, 1440, Depth::Bpp24),
        "the row is too long"
    );
    assert!(
        !card.set_mode(640, 480, Depth::Bpp8),
        "not this monitor's size"
    );
    assert!(
        VideoCard::with_resolution(1024, 5120, 1440).is_some(),
        "1 bit fits 1 MB"
    );
    assert!(VideoCard::with_resolution(256, 5120, 1440).is_none());
    assert!(VideoCard::with_resolution(4096, 6000, 1440).is_none());

    let mut slots = NubusSlots::new();
    assert!(slots.install(0xD, Box::new(card)));
    let regs = 0xFDD0_0000;
    // The driver's SetMode writes resolution 1 and a depth: only the depth counts.
    assert!(slots.write8(regs + vreg::RES, 1));
    assert!(slots.write8(regs + vreg::DEPTH, 8));
    assert_eq!(slots.read8(regs + vreg::RES), Some(1));
    let f = slots.color_frame().unwrap();
    assert_eq!((f.width, f.height, f.depth), (5120, 1440, Depth::Bpp8));
    assert_eq!(f.stride, 5120);
    // The last pixel of the frame is reachable in the super slot space.
    let last = 5120 * 1440 - 1;
    assert!(slots.write8(super_base(0xD) + last, 0x5A));
    // Mode IDs: one per depth up to 16 bits, all of resolution 1.
    let rom = slots.card(0xD).unwrap().rom().to_vec();
    let state = slots.card(0xD).unwrap().save_state();
    let back = VideoCard::from_state(&state).expect("state");
    assert_eq!((back.size(), back.depth()), ((5120, 1440), Depth::Bpp8));
    assert_eq!(back.native(), Some((5120, 1440)));
    assert_eq!(back.vram[last as usize], 0x5A);
    let mut again = NubusSlots::new();
    assert!(again.install(0xD, Box::new(back)));
    assert_eq!(again.card(0xD).unwrap().rom(), rom.as_slice());
}

/// The sRsrc_Flags of each video sResource of a Declaration ROM, by spID.
fn video_flags(rom: &[u8]) -> Vec<(u8, u32)> {
    parse_rom(rom)
        .expect("valid ROM")
        .into_iter()
        .filter(|r| r.id >= 0x80)
        .map(|r| (r.id, r.flags.expect("sRsrc_Flags")))
        .collect()
}

/// Monitor settings: one video sResource per screen size, each with an
/// spID that never changes, the one the card starts with marked
/// fOpenAtStart. The driver's Open (ACTIVE) picks the size,
/// SetDefaultMode (DEFAULT) the size for the next start; the mark moves
/// only when the Slot Manager scans the slot again, and a reset stops
/// interrupts.
#[test]
fn monitor_settings_keep_their_ids_and_the_chosen_one_opens_at_the_next_slot_scan() {
    let card = VideoCard::with_resolution(32 * 1024, 640, 480).expect("card");
    assert_eq!(card.settings().len(), mac_core::colorfb::SCREEN_SIZES.len());
    let small = card.sp_id_of((640, 480)).expect("640x480");
    assert_eq!(card.start_id(), Some(small));
    assert_eq!(card.selected_size(), Some((640, 480)));
    for (i, size) in card.settings().iter().enumerate() {
        assert_eq!(card.sp_id_of(*size), Some(0x80 + i as u8));
    }
    let open: Vec<u8> = video_flags(card.rom())
        .iter()
        .filter(|f| f.1 & 2 != 0)
        .map(|f| f.0)
        .collect();
    assert_eq!(open, [small], "one setting has fOpenAtStart");
    // Each setting is a video sResource of its own.
    let listed = parse_rom(card.rom()).expect("valid ROM");
    assert_eq!(listed.len(), 1 + card.settings().len());
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xD, Box::new(card)));
    let regs = 0xFDD0_0000;
    let v = |s: &NubusSlots| s.video_card().expect("card").1.sp_id_of((5120, 1440));
    let wide = v(&slots).expect("a 5120x1440 setting");
    assert_ne!(wide, small);
    assert_eq!(slots.read8(regs + vreg::DEFAULT), Some(small));
    // The guest picks the wide setting: nothing changes yet.
    let rom_before = slots.card(0xD).unwrap().rom().to_vec();
    assert!(slots.write8(regs + vreg::DEFAULT, wide));
    assert!(!slots.write8(regs + vreg::DEFAULT, 0xFE), "no such setting");
    assert_eq!(slots.read8(regs + vreg::DEFAULT), Some(wide));
    assert_eq!(slots.card(0xD).unwrap().rom(), rom_before.as_slice());
    let card = slots.video_card().unwrap().1;
    assert_eq!(
        (card.size(), card.selected_size()),
        ((640, 480), Some((5120, 1440)))
    );
    // A save state taken now keeps both the screen in use and the choice.
    let back = VideoCard::from_state(&card.state_bytes()).expect("state");
    assert_eq!(
        (back.size(), back.selected_size()),
        ((640, 480), Some((5120, 1440)))
    );
    assert_eq!(
        (back.sp_id_of((640, 480)), back.start_id()),
        (Some(small), Some(wide))
    );
    // The restart: reset line, then the Slot Manager tests the slot's last byte.
    assert!(slots.write8(regs + vreg::IRQ_ENABLE, 1));
    slots.vblank();
    assert_ne!(slots.irq_lines(), 0);
    slots.reset();
    assert_eq!(slots.irq_lines(), 0, "a reset card does not interrupt");
    slots.vblank();
    assert_eq!(slots.irq_lines(), 0);
    let _ = slots.read8(0xFDFF_FFFF);
    assert_ne!(slots.card(0xD).unwrap().rom(), rom_before.as_slice());
    assert_eq!(v(&slots), Some(wide), "the settings keep their spIDs");
    let open: Vec<u8> = video_flags(slots.card(0xD).unwrap().rom())
        .iter()
        .filter(|f| f.1 & 2 != 0)
        .map(|f| f.0)
        .collect();
    assert_eq!(open, [wide], "the chosen setting opens at start-up now");
    // The driver is opened for that sResource: the wide screen, 1 bit.
    assert!(slots.write8(regs + vreg::ACTIVE, wide));
    let f = slots.color_frame().unwrap();
    assert_eq!((f.width, f.height, f.depth), (5120, 1440, Depth::Bpp1));
    assert_eq!(slots.read8(regs + vreg::DEFAULT), Some(wide));
    // The multi-resolution card has no settings and accepts the writes.
    let mut plain = NubusSlots::new();
    assert!(plain.install(0xE, Box::new(VideoCard::new(1024))));
    assert!(plain.write8(0xFEE0_0000 + vreg::ACTIVE, 0x80));
    assert!(plain.write8(0xFEE0_0000 + vreg::DEFAULT, 0x80));
    assert_eq!(plain.read8(0xFEE0_0000 + vreg::DEFAULT), Some(0x80));
    assert_eq!(plain.video_card().unwrap().1.selected_size(), None);
}

/// The blitter registers: fill, overlapping copy, pattern fill and
/// invert on the visible frame, with the status byte and the frame
/// buffer staying what direct pixel writes would give.
#[test]
fn the_blitter_registers_fill_copy_pattern_and_invert() {
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xD, Box::new(VideoCard::new(4096))));
    let regs = 0xFDD0_0000u32;
    assert!(slots.write8(regs + vreg::DEPTH, 8));
    let word = |s: &mut NubusSlots, r: u32, v: i16| {
        assert!(s.write(regs + r, 2, u32::from(v as u16)));
    };
    let px = |s: &mut NubusSlots, x: u32, y: u32| s.read8(super_base(0xD) + y * 640 + x).unwrap();
    // Fill (10,20) 100x50 with pixel $2A.
    word(&mut slots, vreg::BLT_DST_X, 10);
    word(&mut slots, vreg::BLT_DST_Y, 20);
    word(&mut slots, vreg::BLT_WIDTH, 100);
    word(&mut slots, vreg::BLT_HEIGHT, 50);
    assert!(slots.write(regs + vreg::BLT_COLOR, 4, 0x2A));
    assert!(slots.write8(regs + vreg::BLT_COMMAND, vreg::BLT_FILL));
    assert_eq!(slots.read8(regs + vreg::BLT_STATUS), Some(0));
    assert_eq!(
        (px(&mut slots, 10, 20), px(&mut slots, 109, 69)),
        (0x2A, 0x2A)
    );
    assert_eq!(
        (
            px(&mut slots, 9, 20),
            px(&mut slots, 110, 69),
            px(&mut slots, 10, 70)
        ),
        (0, 0, 0)
    );
    // The registers read back.
    assert_eq!(slots.read(regs + vreg::BLT_WIDTH, 2), Some(100));
    assert_eq!(slots.read(regs + vreg::BLT_COLOR, 4), Some(0x2A));
    // Copy it 30 pixels right and 10 down: overlapping, like a scroll.
    word(&mut slots, vreg::BLT_SRC_X, 10);
    word(&mut slots, vreg::BLT_SRC_Y, 20);
    word(&mut slots, vreg::BLT_DST_X, 40);
    word(&mut slots, vreg::BLT_DST_Y, 30);
    assert!(slots.write8(regs + vreg::BLT_COMMAND, vreg::BLT_COPY));
    assert_eq!(slots.read8(regs + vreg::BLT_STATUS), Some(0));
    assert_eq!(
        (
            px(&mut slots, 139, 79),
            px(&mut slots, 140, 79),
            px(&mut slots, 139, 80)
        ),
        (0x2A, 0, 0)
    );
    assert_eq!(px(&mut slots, 10, 20), 0x2A, "the source stays");
    // Pattern fill: vertical stripes, anchored at x = 1.
    word(&mut slots, vreg::BLT_DST_X, 200);
    word(&mut slots, vreg::BLT_DST_Y, 100);
    word(&mut slots, vreg::BLT_WIDTH, 16);
    word(&mut slots, vreg::BLT_HEIGHT, 4);
    for i in 0..8 {
        assert!(slots.write8(regs + vreg::BLT_PATTERN + i, 0x80));
    }
    assert!(slots.write(regs + vreg::BLT_COLOR, 4, 7));
    assert!(slots.write(regs + vreg::BLT_BACKGROUND, 4, 3));
    assert!(slots.write8(regs + vreg::BLT_ORIGIN_X, 1));
    assert!(slots.write8(regs + vreg::BLT_ORIGIN_Y, 0));
    assert!(slots.write8(regs + vreg::BLT_COMMAND, vreg::BLT_PATTERN_FILL));
    let row: Vec<u8> = (200..216).map(|x| px(&mut slots, x, 101)).collect();
    assert_eq!(row, [3, 7, 3, 3, 3, 3, 3, 3, 3, 7, 3, 3, 3, 3, 3, 3]);
    // Invert.
    assert!(slots.write8(regs + vreg::BLT_COMMAND, vreg::BLT_INVERT));
    assert_eq!(
        (px(&mut slots, 200, 101), px(&mut slots, 201, 101)),
        (0xFC, 0xF8)
    );
    // Off the screen, or an unknown command: nothing drawn, status 1.
    word(&mut slots, vreg::BLT_DST_X, 700);
    assert!(slots.write8(regs + vreg::BLT_COMMAND, vreg::BLT_FILL));
    assert_eq!(slots.read8(regs + vreg::BLT_STATUS), Some(1));
    word(&mut slots, vreg::BLT_DST_X, 0);
    assert!(slots.write8(regs + vreg::BLT_COMMAND, 9));
    assert_eq!(slots.read8(regs + vreg::BLT_STATUS), Some(1));
    assert_eq!(slots.video_card().unwrap().1.blits, 6);
    // Word and long accesses reach the same memory as byte accesses.
    let m = slots
        .super_slice(super_base(0xD) + 20 * 640 + 10, 2)
        .expect("frame memory");
    assert_eq!(m, [0x2A, 0x2A]);
    m[0] = 0x55;
    assert_eq!(px(&mut slots, 10, 20), 0x55);
    assert!(
        slots
            .super_slice(0xD000_0000 + (4096 << 10) - 1, 2)
            .is_none(),
        "past the end"
    );
    assert!(slots.super_slice(0xE000_0000, 2).is_none(), "an empty slot");
}

/// The card interrupts at a vertical blank once its driver has enabled
/// that, until the VBL register is read; the state keeps the enable.
#[test]
fn the_video_card_raises_its_slot_interrupt_at_the_vertical_blank() {
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xD, Box::new(VideoCard::new(1024))));
    let std = 0xFD00_0000;
    slots.vblank();
    assert_eq!(slots.irq_lines(), 0, "not enabled yet");
    assert_eq!(slots.read8(std + vreg::VBL), Some(1));
    assert!(slots.write8(std + vreg::IRQ_ENABLE, 1));
    assert_eq!(slots.read8(std + vreg::IRQ_ENABLE), Some(1));
    assert_eq!(slots.irq_lines(), 0, "no blank since the flag was read");
    slots.vblank();
    assert_eq!(slots.irq_lines(), 1 << (0xD - 9), "slot $D's line");
    // A save state taken now restores the pending interrupt.
    let bytes = slots.card(0xD).unwrap().save_state();
    let back = VideoCard::from_state(&bytes).expect("state");
    assert!(back.irq());
    // Reading the flag is the acknowledge.
    assert_eq!(slots.read8(std + vreg::VBL), Some(1));
    assert_eq!(slots.irq_lines(), 0);
    assert!(slots.write8(std + vreg::IRQ_ENABLE, 0));
    slots.vblank();
    assert_eq!(slots.irq_lines(), 0, "disabled");
    assert!(NubusSlots::is_register(std + vreg::VBL));
    assert!(!NubusSlots::is_register(std + 0x1000));
}

#[test]
fn the_card_shows_what_the_mac_draws_at_every_depth() {
    let mut card = VideoCard::new(2048);
    assert!(card.set_mode(640, 480, Depth::Bpp8));
    card.vram_mut()[0] = 215; // first pixel: a ramp red in the default CLUT
    card.vram_mut()[1] = 255;
    let mut out = Vec::new();
    card.color_frame().unwrap().to_xrgb(&mut out);
    assert_eq!(out.len(), 640 * 480);
    assert_eq!(out[0], 0xEE0000);
    assert_eq!(out[1], 0x000000);
    // 16-bit direct.
    assert!(card.set_mode(832, 624, Depth::Bpp16));
    card.vram_mut()[0] = 0x7C;
    card.vram_mut()[1] = 0x00;
    card.color_frame().unwrap().to_xrgb(&mut out);
    assert_eq!((out.len(), out[0]), (832 * 624, 0xFF0000));
    // 24-bit direct at 640x480 (2 MB).
    assert!(card.set_mode(640, 480, Depth::Bpp24));
    card.vram_mut()[..4].copy_from_slice(&[0, 1, 2, 3]);
    card.color_frame().unwrap().to_xrgb(&mut out);
    assert_eq!(out[0], 0x010203);
    // 512x384 and 1 bit.
    assert!(card.set_mode(512, 384, Depth::Bpp1));
    card.vram_mut()[0] = 0b1000_0000;
    card.color_frame().unwrap().to_xrgb(&mut out);
    assert_eq!((out.len(), out[0], out[1]), (512 * 384, 0x000000, 0xFFFFFF));
    // Modes the VRAM cannot hold are refused, as are odd sizes.
    let mut small = VideoCard::new(512);
    assert!(!small.set_mode(1024, 768, Depth::Bpp8));
    assert!(small.set_mode(640, 480, Depth::Bpp8));
    assert!(!small.set_mode(700, 500, Depth::Bpp1));
}

/// A mode switch through the driver's calls (the depth register that
/// cscSetMode writes, and cscSwitchMode's record in the mailbox) changes
/// the size, the row length and the pixel format of the frame the card
/// hands out in the same step: 640x480 at 8 bits to 1024x768 at 16 and
/// at 32 bits, and back.
#[test]
fn a_mode_switch_through_the_driver_changes_the_frame_at_once() {
    let card = VideoCard::with_resolution(32 * 1024, 640, 480).expect("card");
    let big = u32::from(card.sp_id_of((1024, 768)).expect("a 1024x768 setting"));
    let small = u32::from(card.sp_id_of((640, 480)).expect("a 640x480 setting"));
    let mut slots = NubusSlots::new();
    assert!(slots.install(0xC, Box::new(card)));
    let regs = 0xFCC0_0000;
    let frame = |s: &NubusSlots| {
        let f = s.color_frame().expect("a frame");
        assert!(f.vram.len() >= f.stride * f.height as usize);
        (f.width, f.height, f.stride, f.depth)
    };
    // The driver's Open, then cscSetMode to 8 bits.
    assert!(slots.write8(regs + vreg::ACTIVE, small as u8));
    assert_eq!(frame(&slots), (640, 480, 80, Depth::Bpp1));
    assert!(slots.write8(regs + vreg::DEPTH, 8));
    assert_eq!(frame(&slots), (640, 480, 640, Depth::Bpp8));
    // cscSwitchMode: csMode, csData, csPage.
    let switch = |s: &mut NubusSlots, mode: u16, id: u32| {
        let mut rec = [0u8; 12];
        rec[..2].copy_from_slice(&mode.to_be_bytes());
        rec[2..6].copy_from_slice(&id.to_be_bytes());
        for (i, b) in rec.iter().enumerate() {
            assert!(s.write8(regs + vreg::MBOX + i as u32, *b));
        }
        assert!(s.write8(regs + vreg::CALL, 10));
        let c = s.video_card().expect("card").1;
        (c.calls.last().copied(), c.size(), c.depth())
    };
    assert_eq!(
        switch(&mut slots, 0x84, big),
        (Some((false, 10, 0)), (1024, 768), Depth::Bpp16)
    );
    assert_eq!(frame(&slots), (1024, 768, 2048, Depth::Bpp16));
    assert_eq!(
        switch(&mut slots, 0x85, big),
        (Some((false, 10, 0)), (1024, 768), Depth::Bpp24)
    );
    assert_eq!(frame(&slots), (1024, 768, 4096, Depth::Bpp24));
    // A mode the card does not have changes nothing.
    assert_eq!(switch(&mut slots, 0x86, big).0, Some((false, 10, -50)));
    assert_eq!(frame(&slots), (1024, 768, 4096, Depth::Bpp24));
    assert_eq!(
        switch(&mut slots, 0x83, small),
        (Some((false, 10, 0)), (640, 480), Depth::Bpp8)
    );
    assert_eq!(frame(&slots), (640, 480, 640, Depth::Bpp8));
    // A save state taken in a mode comes back in it.
    switch(&mut slots, 0x84, big);
    let c = slots.video_card().expect("card").1;
    let back = VideoCard::from_state(&c.state_bytes()).expect("state");
    assert_eq!((back.size(), back.depth()), ((1024, 768), Depth::Bpp16));
}

/// No mode claims a 32-bit clean base address in its video parameters
/// (`vpVersion` 4): a pixel map the guest copies from the screen's would
/// inherit it (see `vp_block`). The slot resources still ask for 32-bit
/// mode (`sRsrc_Flags` bit 2).
#[test]
fn no_mode_marks_its_base_address_32_bit_clean() {
    for depth in Depth::ALL {
        let vp = vp_block(0x1234_5678, 1024, 768, depth);
        assert_eq!(vp.len(), 46);
        assert_eq!(&vp[18..20], &[0, 0], "vpVersion at {depth:?}");
        assert_eq!(&vp[4..8], &0x1234_5678u32.to_be_bytes());
    }
    let card = VideoCard::with_resolution(32 * 1024, 640, 480).expect("card");
    assert!(video_flags(card.rom()).iter().all(|f| f.1 & 4 != 0));
}
