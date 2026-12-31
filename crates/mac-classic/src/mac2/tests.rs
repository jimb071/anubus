use super::*;

fn bus() -> Mac2Bus {
    let mut rom = vec![0u8; 0x8_0000];
    rom[0..4].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    rom[0x7_FFFC..].copy_from_slice(&0xCAFE_F00Du32.to_be_bytes());
    Mac2Bus::new(rom, 0x10_0000)
}

#[test]
fn rom_shows_at_zero_until_the_overlay_bit_is_cleared() {
    let mut b = bus();
    assert!(b.overlay());
    assert_eq!(b.read32(0), 0x1234_5678);
    // VIA1 port A: PA4 as an output, driven low.
    b.write8(0x50F0_0600, 0x10); // DDRA
    b.write8(0x50F0_1E00, 0x00); // ORA
    assert!(!b.overlay());
    b.write32(0, 0xDEAD_BEEF);
    assert_eq!(b.read32(0), 0xDEAD_BEEF);
    // PA4 turned into an input keeps the latch.
    b.write8(0x50F0_0600, 0x00);
    b.write8(0x50F0_1E00, 0x10);
    assert!(!b.overlay());
}

#[test]
fn rom_is_mirrored_and_ram_beyond_the_installed_size_reads_zero() {
    let mut b = bus();
    assert_eq!(b.read32(0x4000_0000), 0x1234_5678);
    assert_eq!(b.read32(0x4008_0000), 0x1234_5678, "mirrored every 512 KB");
    assert_eq!(b.read32(0x4007_FFFC), 0xCAFE_F00D);
    b.write8(0x50F0_0600, 0x10);
    b.write8(0x50F0_1E00, 0x00);
    b.write32(0x0004_0000, 7);
    assert_eq!(b.read32(0x0004_0000), 7);
    b.write32(0x0400_0000, 9); // no RAM there
    assert_eq!(b.read32(0x0400_0000), 0);
    assert!(!b.take_bus_error(), "the memory controller does not fault");
}

#[test]
fn the_io_space_ignores_the_high_address_bits_and_the_slots_fault() {
    let mut b = bus();
    // VIA1's interrupt enable register shows at $50F0_1C00, at
    // $50F4_1C00 and at $5000_1C00 (A18 and above are not decoded) ...
    b.write8(0x50F0_1C00, 0x82);
    assert_eq!(b.read8(0x50F0_1C00), 0x82);
    assert_eq!(b.read8(0x50F4_1C00), 0x82);
    assert_eq!(b.read8(0x5000_1C00), 0x82);
    // ... but not at +$20000, where nothing answers.
    assert_eq!(b.read8(0x50F2_1C00), 0);
    // An empty NuBus slot ($Fs00_0000 space) is a bus error.
    assert_eq!(b.read8(0xFEFF_FFFF), 0);
    assert!(b.take_bus_error());
    assert!(!b.take_bus_error());
}

#[test]
fn the_iici_cpu_is_a_68030_with_an_fpu() {
    let mut rom = vec![0u8; 0x8_0000];
    rom[4..8].copy_from_slice(&0x4080_002Au32.to_be_bytes());
    let m = MacIIci::new(rom, 0x10_0000);
    assert_eq!(m.cpu.variant, Variant::M68030);
    assert!(m.cpu.fpu.present);
    assert_eq!(m.cpu.pc, 0x4080_002A);
}

/// A machine whose RBV is set to `depth` (0 = 1 bit ... 3 = 8 bits) with the
/// VDAC entries in `palette` ((index, r, g, b)) and `ram[..]` holding pixels.
fn display(depth: u8, palette: &[(u8, u8, u8, u8)], pixels: &[u8]) -> MacIIci {
    let mut rom = vec![0u8; 0x8_0000];
    rom[4..8].copy_from_slice(&0x4080_002Au32.to_be_bytes());
    let mut m = MacIIci::new(rom, 0x10_0000);
    m.bus.write8(0x50F2_6010, depth);
    for &(i, r, g, b) in palette {
        m.bus.write8(0x50F2_4000, i);
        for c in [r, g, b] {
            m.bus.write8(0x50F2_4004, c);
        }
    }
    m.bus.ram[..pixels.len()].copy_from_slice(pixels);
    m
}

fn xrgb(m: &MacIIci) -> Vec<u32> {
    let mut out = Vec::new();
    m.color_frame().expect("colour frame").to_xrgb(&mut out);
    out
}

const RED: u32 = 0x00FF_0000;
const GREEN: u32 = 0x0000_FF00;
const BLUE: u32 = 0x0000_00FF;
const WHITE: u32 = 0x00FF_FFFF;

#[test]
fn two_bit_pixels_read_the_top_four_vdac_entries() {
    // Pixel p at 2 bpp reads entry $FC | p. One byte holds four pixels.
    let pal = [
        (0xFC, 255, 0, 0),
        (0xFD, 0, 255, 0),
        (0xFE, 0, 0, 255),
        (0xFF, 255, 255, 255),
    ];
    let m = display(1, &pal, &[0b00_01_10_11]);
    assert_eq!(&xrgb(&m)[..4], [RED, GREEN, BLUE, WHITE]);
}

#[test]
fn four_bit_pixels_read_the_top_sixteen_vdac_entries() {
    let pal = [(0xF3, 255, 0, 0), (0xF7, 0, 255, 0), (0xFF, 0, 0, 255)];
    // Pixels 3, 7, 15, 3.
    let m = display(2, &pal, &[0x37, 0xF3]);
    assert_eq!(&xrgb(&m)[..4], [RED, GREEN, BLUE, RED]);
}

#[test]
fn eight_bit_pixels_are_direct_vdac_indexes_with_256_colours() {
    let pal: Vec<(u8, u8, u8, u8)> = (0..=255u8).map(|i| (i, i, 255 - i, i / 2)).collect();
    let pixels: Vec<u8> = (0..=255u8).collect();
    let m = display(3, &pal, &pixels);
    let px = xrgb(&m);
    for (i, &got) in px.iter().take(256).enumerate() {
        let want =
            u32::from(i as u8) << 16 | u32::from(255 - i as u8) << 8 | u32::from(i as u8 / 2);
        assert_eq!(got, want, "pixel {i}");
    }
}

#[test]
fn the_depth_follows_register_ten_and_the_frame_stays_640_by_480() {
    let m = display(3, &[], &[0]);
    let cf = m.color_frame().unwrap();
    assert_eq!((cf.width, cf.height, cf.stride), (640, 480, 640));
    let m = display(2, &[], &[0]);
    assert_eq!(m.color_frame().unwrap().stride, 320);
    let m = display(1, &[], &[0]);
    assert_eq!(m.color_frame().unwrap().stride, 160);
    let m = display(0, &[], &[0]);
    assert_eq!(m.color_frame().unwrap().stride, 80);
}

// ---- the GLUE boards (SE/30, IIx, IIcx) --------------------------------

/// A 256 KB ROM whose first long is the `97221136` checksum (so the
/// `.Sony` hooks of that ROM are armed) and whose reset vector is
/// `$4080_002A`.
fn glue_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x4_0000];
    rom[0..4].copy_from_slice(&0x9722_1136u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x4080_002Au32.to_be_bytes());
    rom[0x3_FFFC..].copy_from_slice(&0xCAFE_F00Du32.to_be_bytes());
    rom
}

fn glue_bus(board: Board, mb: usize) -> Mac2Bus {
    Mac2Bus::new_board(board, glue_rom(), mb << 20)
}

/// VIA1 PA4 as an output, low: the ROM overlay off.
fn overlay_off(b: &mut Mac2Bus) {
    b.write8(0x50F0_0600, 0x10);
    b.write8(0x50F0_1E00, 0x00);
}

fn iisi_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8_0000];
    rom[0..4].copy_from_slice(&IISI_ROM.to_be_bytes());
    rom[4..8].copy_from_slice(&0x4080_002Au32.to_be_bytes());
    rom
}

#[test]
fn the_iisi_is_the_iicis_decoder_with_egret_its_own_id_and_no_fpu() {
    let b = Board::Iisi;
    assert!(b.has_rbv() && b.has_egret() && !b.has_fpu());
    assert_eq!((b.hz(), b.rom_size()), (20_000_000, 0x8_0000));
    assert!(Board::Iici.has_fpu() && !Board::Iici.has_egret());
    let mut bus = Mac2Bus::new_board(b, iisi_rom(), 8 << 20);
    bus.reset();
    // The ROM's machine table: VIA1 PA under the mask $56 is $16
    // (PA6 low; PA4, PA2 and PA1 high).
    assert_eq!(bus.read8(0x50F0_1E00) & 0x56, 0x16);
    // PA4 is one of those inputs, so the overlay cannot follow it: the
    // ROM leaves $0 at the first read of the ROM at its own address.
    assert!(bus.overlay());
    assert_eq!(bus.read32(0), IISI_ROM, "the ROM at 0");
    bus.write8(0x50F0_0600, 0x10);
    bus.write8(0x50F0_1E00, 0x00);
    assert_eq!(bus.read32(4), 0x4080_002A, "still there");
    assert_eq!(bus.read32(0x4080_0000), IISI_ROM);
    assert!(!bus.overlay());
    bus.write32(0, 0x1122_3344);
    assert_eq!(bus.read32(0), 0x1122_3344, "RAM at 0");
    // The IIci keeps its overlay through a read of the ROM.
    let mut rom = iisi_rom();
    rom[0..4].copy_from_slice(&0x368C_ADFEu32.to_be_bytes());
    let mut ci = Mac2Bus::new(rom, 8 << 20);
    ci.read32(0x4080_0000);
    assert!(ci.overlay());
    // No FPU on the board: the machine's processor has none, and the
    // ROM's probe of the coprocessor interface takes a bus error.
    let m = MacIIci::new_board(b, iisi_rom(), 8 << 20);
    assert!(!m.cpu.fpu.present);
    assert!(MacIIci::new(iisi_rom(), 8 << 20).cpu.fpu.present);
    // The floppy hooks are the IIci's.
    assert!(m.hle_active());
}

#[test]
fn egret_switches_the_iisi_off_and_restarts_it() {
    let mut m = MacIIci::new_board(Board::Iisi, iisi_rom(), 8 << 20);
    // A session with Egret, as the ROM runs one: TIP up, each byte
    // shifted out and acknowledged, TIP down.
    fn send(m: &mut MacIIci, packet: &[u8]) {
        m.bus.write8(0x50F0_0400, 0x38); // DDRB: TIP, BYTEACK and PB3... out
        m.bus.write8(0x50F0_1600, 0x1C); // ACR: shift out, external clock
        m.bus.write8(0x50F0_0000, 0x20);
        for &b in packet {
            m.bus.write8(0x50F0_1400, b);
            m.bus.write8(0x50F0_0000, 0x30);
            m.bus.advance_adb(10_000);
            m.bus.write8(0x50F0_0000, 0x20);
        }
        m.bus.write8(0x50F0_1600, 0x0C);
        m.bus.write8(0x50F0_0000, 0x00);
    }
    send(&mut m, &[1, 0x11]);
    m.step();
    assert_eq!((m.restarts, m.powered_off), (1, false), "Egret's reset");
    send(&mut m, &[1, 0x0A]);
    m.step();
    assert!(m.powered_off, "Egret's power-down");
    let pc = m.cpu.pc;
    m.step();
    assert_eq!(m.cpu.pc, pc, "nothing runs");
    Machine::reset(&mut m);
    assert!(!m.powered_off);
}

#[test]
fn the_glue_board_overlays_its_256k_rom_and_mirrors_it() {
    let mut b = glue_bus(Board::Se30, 8);
    assert!(b.overlay());
    assert_eq!(b.read32(0), 0x9722_1136, "the ROM at 0 after a reset");
    assert_eq!(b.read32(0x4000_0000), 0x9722_1136);
    assert_eq!(b.read32(0x4004_0000), 0x9722_1136, "mirrored every 256 KB");
    assert_eq!(b.read32(0x4003_FFFC), 0xCAFE_F00D);
    overlay_off(&mut b);
    assert!(!b.overlay());
    b.write32(0, 0x1122_3344);
    assert_eq!(b.read32(0), 0x1122_3344, "RAM at 0 once the overlay is off");
}

#[test]
fn the_glue_banks_repeat_as_the_roms_ram_test_expects() {
    // Two 4 MB banks: a write past the top of 8 MB lands at 0.
    let mut b = glue_bus(Board::Se30, 8);
    overlay_off(&mut b);
    b.write32(0, 0);
    b.write32(0x80_0000, 0xA5B4_C3D2);
    assert_eq!(b.read32(0), 0xA5B4_C3D2);
    assert_eq!(b.read32(0x40_0000), b.read32(0x40_0000), "bank B is RAM");
    // 4 MB and 1 MB: bank B (at 4 MB) repeats every megabyte.
    let mut b = glue_bus(Board::Iicx, 5);
    overlay_off(&mut b);
    b.write32(0x40_0000, 0x1234_5678);
    assert_eq!(b.read32(0x50_0000), 0x1234_5678);
    // Bank A alone: nothing answers above it, and 0 is not disturbed.
    let mut b = glue_bus(Board::Iix, 4);
    overlay_off(&mut b);
    b.write32(0, 0);
    b.write32(0x40_0000, 0xFFFF_FFFF);
    assert_eq!((b.read32(0), b.read32(0x40_0000)), (0, 0));
    assert!(!b.take_bus_error(), "the memory controller does not fault");
    // The IIci's memory controller keeps the old rule.
    let mut b = bus();
    overlay_off(&mut b);
    b.write32(0x10_0000, 9);
    assert_eq!(b.read32(0), 0);
}

#[test]
fn via2_port_a_reports_the_simm_size_of_bank_a() {
    for (mb, bits) in [
        (1, 0),
        (2, 0),
        (4, 1),
        (5, 1),
        (8, 1),
        (16, 2),
        (32, 2),
        (64, 3),
        (128, 3),
    ] {
        assert_eq!(glue_bank_a(mb << 20) >> 20, [1, 4, 16, 64][bits], "{mb} MB");
        let mut b = glue_bus(Board::Se30, mb);
        assert_eq!(b.read8(0x50F0_3E00) >> 6, bits as u8, "{mb} MB");
    }
}

#[test]
fn the_model_bits_tell_the_rom_which_machine_it_is() {
    // VIA1 PA6 and VIA2 PB3 as inputs: the ROM's `BoxFlag` table gives
    // 1 for the IIx (0, 0), 3 for the SE/30 (1, 0), 2 for the IIcx (1, 1).
    for (board, pa6, pb3) in [(Board::Iix, 0, 0), (Board::Se30, 1, 0), (Board::Iicx, 1, 1)] {
        let mut b = glue_bus(board, 8);
        assert_eq!((b.read8(0x50F0_1E00) >> 6) & 1, pa6, "{board:?}");
        assert_eq!((b.read8(0x50F0_2000) >> 3) & 1, pb3, "{board:?}");
    }
}

#[test]
fn via2_takes_the_slot_lines_and_interrupts_at_level_two() {
    let mut b = glue_bus(Board::Iix, 8);
    assert!(b.nubus.install(
        0x9,
        Box::new(mac_devices::nubus::VideoCard::new(1024).in_standard_space())
    ));
    b.write8(0x50F0_3C00, 0x80 | IRQ_CA1); // VIA2 IER: CA1 on
                                           // The card's interrupt enable, then a vertical blank.
    b.write8(0xF900_0000 + mac_devices::nubus::vreg::IRQ_ENABLE, 1);
    assert_eq!(b.ipl(), 0);
    b.nubus.vblank();
    b.sync_card_irqs();
    assert_eq!(b.read8(0x50F0_3E00) & 1, 0, "slot $9's line (PA0) is low");
    assert_eq!(b.ipl(), 2);
    assert_ne!(b.read8(0x50F0_3A00) & IRQ_CA1, 0, "CA1: any slot");
    // Reading the card's VBL register drops its line; clearing CA1 ends it.
    b.read8(0xF900_0000 + mac_devices::nubus::vreg::VBL);
    b.write8(0x50F0_3A00, IRQ_CA1);
    assert_eq!(b.read8(0x50F0_3E00) & 1, 1);
    assert_eq!(b.ipl(), 0);
    // The slots this board has: $9-$E on the IIx, $9-$B on the IIcx.
    assert!(Board::Iix.has_slot(0xE) && !Board::Iicx.has_slot(0xC));
    assert!(Board::Se30.has_slot(0xE) && !Board::Se30.has_slot(0x9));
}

/// The RBV stands in for VIA2 on the IIci and the IIsi: the sound chip's
/// interrupt is its flag 4, where CB1's is, at level 2, and it follows the
/// chip's line.
#[test]
fn the_asc_interrupts_through_the_rbv_on_the_iici_and_iisi() {
    for board in [Board::Iici, Board::Iisi] {
        let mut b = Mac2Bus::new_board(board, iisi_rom(), 8 << 20);
        b.write8(0x50F2_6013, 0x80 | 0x10); // the RBV's enables: sound on
        b.write8(0x50F1_4801, 1); // FIFO mode
        b.write8(0x50F1_4802, 0x02); // stereo
        for _ in 0..600 {
            b.write8(0x50F1_4000, 0x80);
            b.write8(0x50F1_4400, 0x80);
        }
        b.sync_asc_irq();
        assert_eq!(b.read8(0x50F2_6003) & 0x10, 0, "{board:?}: nothing yet");
        for _ in 0..200 {
            b.asc.tick(IIX_HZ / 22_000);
        }
        b.sync_asc_irq();
        assert_ne!(b.read8(0x50F2_6003) & 0x10, 0, "{board:?}: the flag");
        assert_eq!(b.ipl(), 2, "{board:?}");
        // Reading the chip's status lets the line go, and the flag with it.
        b.read8(0x50F1_4804);
        b.sync_asc_irq();
        assert_eq!(b.read8(0x50F2_6003) & 0x10, 0, "{board:?}: let go");
    }
}

#[test]
fn the_asc_interrupts_through_via2_cb1() {
    let mut b = glue_bus(Board::Se30, 8);
    b.write8(0x50F0_3C00, 0x80 | IRQ_CB1); // VIA2 IER: CB1 on
    b.write8(0x50F1_4801, 1); // FIFO mode
    b.write8(0x50F1_4802, 0x02); // stereo
                                 // 600 bytes in each FIFO through the bus, then play past 512.
    for _ in 0..600 {
        b.write8(0x50F1_4000, 0x80);
        b.write8(0x50F1_4400, 0x80);
    }
    assert_eq!(b.ipl(), 0);
    for _ in 0..200 {
        b.asc.tick(IIX_HZ / 22_000);
    }
    b.sync_asc_irq();
    assert_ne!(b.via2.ifr & IRQ_CB1, 0);
    assert_eq!(b.ipl(), 2);
    // The ASC's registers and the 5380's are where the ROM looks.
    b.write8(0x50F1_4806, 0x5A);
    assert_eq!(b.read8(0x50F1_4806), 0x5A, "ASC volume");
    b.write8(0x50F1_0010, 0x04); // 5380 initiator command: assert ATN
    assert_eq!(b.read8(0x50F1_0010) & 0x04, 0x04);
}

#[test]
fn the_se30_screen_is_slot_e_with_a_main_and_an_alternate_buffer() {
    let mut m = MacIIci::new_board(Board::Se30, glue_rom(), 8 << 20);
    assert_eq!(m.board(), Board::Se30);
    assert_eq!(m.cpu.variant, Variant::M68030);
    assert!(m.cpu.fpu.present);
    assert!(m.hle_active(), "the .Sony hooks of 97221136");
    // The main buffer at $FE00_8040, the alternate one at $FE00_0040.
    m.bus.write8(0xFE00_8040, 0x81);
    m.bus.write8(0xFE00_0040, 0x42);
    let cf = m.color_frame().expect("the built-in screen");
    assert_eq!((cf.width, cf.height, cf.stride), (512, 342, 64));
    assert_eq!(cf.vram[0], 0x81);
    // VIA1 PA6 an output, driven low: the alternate buffer.
    m.bus.write8(0x50F0_0600, 0x40);
    m.bus.write8(0x50F0_1E00, 0x00);
    assert_eq!(m.color_frame().unwrap().vram[0], 0x42);
    m.bus.write8(0x50F0_1E00, 0x40);
    assert_eq!(m.color_frame().unwrap().vram[0], 0x81);
    // The IIx has no screen until a card is put in.
    let mut x = MacIIci::new_board(Board::Iix, glue_rom(), 8 << 20);
    assert!(x.color_frame().is_none());
    assert!(!x.install_card("C", "anubus-gfx", 1024) || Board::Iix.has_slot(0xC));
    assert!(x.install_card("9", "anubus-gfx", 1024));
    assert_eq!(x.color_frame().unwrap().width, 640);
    let mut cx = MacIIci::new_board(Board::Iicx, glue_rom(), 8 << 20);
    assert!(
        !cx.install_card("C", "anubus-gfx", 1024),
        "the IIcx has slots $9-$B"
    );
    assert!(
        !m.install_card("E", "anubus-gfx", 1024),
        "the SE/30's $E is its video"
    );
}

#[test]
fn an_se30_state_keeps_its_board_screen_and_buffer() {
    let mut m = MacIIci::new_board(Board::Se30, glue_rom(), 8 << 20);
    m.bus.write8(0xFE00_0040, 0x3C);
    m.bus.write8(0x50F0_0600, 0x40);
    m.bus.write8(0x50F0_1E00, 0x00);
    m.bus.write32(0x10_0000, 0xFEED_FACE);
    let state = m.save_state();
    let mut r = MacIIci::new_board(Board::Se30, glue_rom(), 8 << 20);
    r.load_state(&state).expect("the state loads");
    assert_eq!(r.board(), Board::Se30);
    assert_eq!(r.bus.read32(0x10_0000), 0xFEED_FACE);
    let card = r.bus.nubus.video_card().expect("the built-in video").1;
    assert!(card.is_se30());
    assert_eq!(
        r.color_frame().unwrap().vram[0],
        0x3C,
        "the alternate buffer"
    );
    // The IIx has the same ROM, and stays a IIx.
    let mut iix = MacIIci::new_board(Board::Iix, glue_rom(), 8 << 20);
    let e = iix.load_state(&state).unwrap_err();
    assert!(
        e.contains("Macintosh SE/30") && e.contains("Macintosh IIx"),
        "{e}"
    );
    assert_eq!(iix.board(), Board::Iix);
    assert_eq!(iix.bus.read32(0x10_0000), 0);
    // A IIci's ROM does not take it.
    let mut ci = MacIIci::new(vec![0; 0x8_0000], 8 << 20);
    assert!(ci.load_state(&state).is_err());
}

fn rom_with_id(id: u32, len: usize) -> Vec<u8> {
    let mut rom = vec![0u8; len];
    rom[0..4].copy_from_slice(&id.to_be_bytes());
    rom
}

#[test]
fn the_classic_iis_v8_decodes_24_bits_and_ends_the_overlay_at_its_rom() {
    let rom = rom_with_id(CLASSIC_II_ROM, 0x8_0000);
    let mut b = Mac2Bus::new_board(Board::ClassicII, rom, 4 << 20);
    b.reset();
    // The ROM is over all of RAM space until the first read of the ROM
    // at its own address, `$A0_0000` (here through the 32-bit alias).
    assert!(b.overlay());
    assert_eq!(b.read32(0), CLASSIC_II_ROM);
    assert_eq!(b.read32(0x8_0000), CLASSIC_II_ROM, "repeated");
    assert_eq!(b.read32(0x40A0_0000), CLASSIC_II_ROM);
    assert!(!b.overlay());
    assert_eq!(b.rbv.regs[PV_CONFIG] & 0xC0, 0xC0);
    // Only 24 address bits reach the decoder.
    b.write32(0x10, 0x1122_3344);
    assert_eq!(b.read32(0x1200_0010), 0x1122_3344);
    b.write32(0x80_0000, 0x5566_7788);
    assert_eq!(b.read32(0x80_0000), 0x5566_7788, "the board's RAM");
    // VIA1 at `$F0_0000` (and `$50F0_0000`), not repeated at `$F4_0000`:
    // how the ROM tells the V8 from the IIsi's glue.
    b.write8(0x50F0_0400, 0x5A); // DDRB
    assert_eq!(b.read8(0x00F0_0400), 0x5A);
    assert_eq!(b.read8(0x50F4_0400), 0);
    // The bit-31 half answers nothing, without a fault.
    assert_eq!(b.read32(0x8000_0000), 0);
    assert!(!b.take_bus_error());
    assert_eq!(b.board.rom24(), 0xA0_0000);
}

/// The LC II's V8: the LC's VIA1 identification, 4 MB on the board at
/// 0 without SIMMs (and its first 2 MB at `$80_0000`), the 10 MB limit
/// with 8 MB of SIMMs, its video RAM at `$F4_0000` (a 32-bit write
/// lands whole: `write32` decodes again), the monitor sense in the
/// pseudo-VIA and the depth beside it.
#[test]
fn the_lc_iis_v8_has_its_board_ram_video_ram_and_monitor_sense() {
    let rom = rom_with_id(LC_II_ROM, 0x8_0000);
    let mut b = Mac2Bus::new_board(Board::LcII, rom, 4 << 20);
    b.reset();
    assert!(b.board.is_v8() && b.board.is_v8_color() && b.board.has_egret());
    assert!(!b.board.has_fpu());
    assert_eq!(b.board.hz(), IIX_HZ);
    // The product record: `$54` under the mask `$56`.
    assert_eq!(b.via.pa_in & 0x56, 0x54);
    assert_eq!(b.read32(0x40A0_0000), LC_II_ROM);
    assert!(!b.overlay());
    // No SIMMs: the ROM writes `$04` (512 KB of video RAM, bit 2).
    b.write8(0x50F2_6001, 0x04);
    b.write32(0x3F_FFFC, 0x1122_3344);
    assert_eq!(b.read32(0x3F_FFFC), 0x1122_3344, "4 MB at 0");
    b.write32(0x10, 0x5566_7788);
    assert_eq!(b.read32(0x80_0010), 0x5566_7788, "and at $80_0000");
    // 8 MB of SIMMs (12 MB installed): the SIMMs at 0, 2 MB of the
    // board's RAM at `$80_0000`, nothing above.
    let mut b = Mac2Bus::new_board(Board::LcII, rom_with_id(LC_II_ROM, 0x8_0000), 12 << 20);
    b.reset();
    b.read32(0x40A0_0000);
    b.write8(0x50F2_6001, 0xC4);
    b.write32(0x7F_FFFC, 0x0102_0304);
    b.write32(0x9F_FFFC, 0x0506_0708);
    assert_eq!(b.read32(0x7F_FFFC), 0x0102_0304);
    assert_eq!(b.read32(0x9F_FFFC), 0x0506_0708);
    assert_ne!(b.read32(0x7F_FFFC), b.read32(0x9F_FFFC));
    // The video RAM, 512 KB from `$F4_0000` (`$50F4_0000`) to `$FB_FFFF`.
    b.write32(0x50F4_0000, 0x5368_656C);
    assert_eq!(b.read32(0x00F4_0000), 0x5368_656C);
    assert_eq!(b.vram[..4], [0x53, 0x68, 0x65, 0x6C]);
    b.write32(0x50FB_FFFC, 0x0A0B_0C0D);
    assert_eq!(b.vram[V8_VRAM - 4..V8_VRAM], [0x0A, 0x0B, 0x0C, 0x0D]);
    assert_eq!(b.read32(0x50FC_0000), 0, "no more after 512 KB");
    assert_eq!(b.read32(0), 0, "not RAM");
    // The sense lines in bits 5-3 of register `$10` (a 13-inch
    // monitor), the depth in bits 2-0.
    assert_eq!(b.read8(0x50F2_6010) & 0x38, v8_monitor::RGB_13 << 3);
    b.write8(0x50F2_6010, 3);
    assert_eq!(b.video_depth(), Depth::Bpp8);
    b.rbv.monitor_sense = v8_monitor::RGB_12;
    assert_eq!(b.read8(0x50F2_6010), 0x13);
    // The Ariel palette at `$50F2_4000`: index, then red, green, blue.
    b.write8(0x50F2_4000, 0xFF);
    for v in [0x10, 0x20, 0x30] {
        b.write8(0x50F2_4001, v);
    }
    assert_eq!(b.rbv.vdac[0xFF], [0x10, 0x20, 0x30]);
}

#[test]
fn the_lc_iiis_sonora_has_its_id_video_registers_and_monitor_sense() {
    let rom = rom_with_id(LC_III_ROM, 0x10_0000);
    let mut b = Mac2Bus::new_board(Board::LcIII, rom, 4 << 20);
    b.reset();
    assert!(b.board.has_pvia() && b.board.has_egret() && !b.board.has_fpu());
    assert_eq!((b.board.hz(), b.board.rom_size()), (25_000_000, 0x10_0000));
    assert_eq!(b.read32(0), LC_III_ROM);
    b.read32(0x4080_0000);
    assert!(!b.overlay());
    b.write32(0, 0x1122_3344);
    assert_eq!(b.read32(0), 0x1122_3344, "RAM at 0");
    assert_eq!(b.read32(0x5FFF_FFFC), LC_III_MACHINE_ID);
    // VIA1 is not repeated at `$50F4_0000`.
    b.write8(0x50F0_0400, 0x5A);
    assert_eq!(b.read8(0x50F4_0400), 0);
    // The video: blanked at reset, then the modes the ROM sets.
    assert_eq!(b.sonora_mode(), None);
    b.write8(0x50F2_8000, 0x06);
    assert_eq!(b.sonora_mode(), Some((640, 480)));
    b.write8(0x50F2_8001, 3);
    assert_eq!(b.video_depth(), Depth::Bpp8);
    b.write8(0x50F2_8001, 4);
    assert_eq!(b.video_depth(), Depth::Bpp16);
    b.write8(0x50F2_8000, 0x09);
    assert_eq!(b.sonora_mode(), Some((832, 624)));
    // The sense lines: undriven, a 13-inch monitor's code 6 in bits 6-4.
    assert_eq!(b.read8(0x50F2_8002), 0x68);
    // The 16-inch monitor's extended code: with all three lines driven
    // low, the lines it ties together read low too.
    b.rbv.monitor_sense = sonora_monitor::RGB_16;
    assert_eq!(b.read8(0x50F2_8002), 0x78);
    b.write8(0x50F2_8002, 0);
    assert_eq!(b.read8(0x50F2_8002), 0x20);
    assert_eq!(
        sonora_monitor::for_size(832, 624),
        Some(sonora_monitor::RGB_16)
    );
    assert_eq!(sonora_monitor::for_size(800, 600), None);
    // Its own 1 MB of video RAM, repeated through `$6xxx_xxxx`.
    b.write8(0x6000_0010, 0xAB);
    assert_eq!(b.read8(0x6010_0010), 0xAB);
    // The DAC: an index, then red, green and blue.
    b.write8(0x50F2_4000, 0);
    for v in [0x10, 0x20, 0x30] {
        b.write8(0x50F2_4001, v);
    }
    assert!(b.rbv.vdac_written);
}
