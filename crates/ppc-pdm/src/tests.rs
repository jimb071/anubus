//! The PDM board without a ROM: its map, the HMC, AMIC's interrupts, the
//! on-board video, the sound buffers and the SCSI chips.

use super::*;

#[test]
fn the_machine_id_names_each_model() {
    for (model, byte) in [
        (Model::Pm6100, 0x11),
        (Model::Pm7100, 0x12),
        (Model::Pm8100, 0x13),
    ] {
        let mut b = PdmBus::new(model, 0);
        assert_eq!(b.read32(MACHINE_ID), 0xA55A_3000 | byte);
        assert_eq!(b.read8(MACHINE_ID + 3), byte as u8);
    }
}

#[test]
fn the_rom_answers_at_both_places_and_ignores_writes() {
    let mut p = Pdm::new(Model::Pm7100, 0);
    let mut rom = vec![0; ROM_SIZE];
    rom[0x100..0x104].copy_from_slice(&[1, 2, 3, 4]);
    rom[ROM_SIZE - 4..].copy_from_slice(&[9, 8, 7, 6]);
    assert!(p.load_rom(&rom));
    assert!(!p.load_rom(&rom[..0x1000]));
    let b = &mut p.bus;
    assert_eq!(b.read32(ROM_BASE + 0x100), 0x0102_0304);
    assert_eq!(b.read32(ROM_MIRROR + 0x100), 0x0102_0304);
    assert_eq!(b.read32(0xFFFF_FFFC), 0x0908_0706);
    b.write32(ROM_BASE + 0x100, 0);
    assert_eq!(b.read32(ROM_BASE + 0x100), 0x0102_0304);
    // The processor starts at the reset vector in the mirror.
    assert_eq!(p.cpu.pc, 0xFFF0_0100);
}

#[test]
fn the_simms_fill_their_sockets_in_powers_of_two() {
    for model in [Model::Pm7100, Model::Pm8100] {
        let sizes = |mb| socket_sizes(model, mb);
        assert_eq!(sizes(0), Vec::<usize>::new());
        assert_eq!(sizes(8), [8 << 20]);
        // 24 MB is two banks, a 16 MB one and an 8 MB one.
        assert_eq!(sizes(24), [16 << 20, 8 << 20]);
        assert_eq!(sizes(32), [32 << 20]);
        assert_eq!(sizes(64), [32 << 20, 32 << 20]);
        assert_eq!(
            sizes(120),
            [32 << 20, 32 << 20, 32 << 20, 16 << 20, 8 << 20]
        );
        assert_eq!(sizes(1000).len(), SOCKETS, "every window full");
    }
}

/// The 6100's two sockets take a pair of equal SIMMs and are one bank.
#[test]
fn the_6100s_pair_of_simms_is_one_bank() {
    let sizes = |mb| socket_sizes(Model::Pm6100, mb);
    assert_eq!(sizes(0), Vec::<usize>::new());
    for mb in [2, 8, 16, 32, 64, 128, 256] {
        assert_eq!(sizes(mb), [mb << 20], "{mb} MB");
    }
    // What is over a power of two has no socket to go in.
    assert_eq!(sizes(24), [16 << 20]);
    assert_eq!(sizes(1000), [256 << 20], "the window full");
}

/// The 6100's bank answers from `0x08000000`, where its ROM entry looks
/// (the windows of the 7100 answer nothing), and a state keeps it without
/// the 120 MB of nothing before it.
#[test]
fn the_6100s_bank_answers_at_128_mb() {
    let mut p = Pdm::new(Model::Pm6100, 16);
    let b = &mut p.bus;
    assert_eq!(b.sockets, [16 << 20]);
    assert_eq!(b.ram.len(), (128 + 16) << 20);
    let top = SOCKET_BASE_6100 + (16 << 20);
    for (pa, v) in [
        (0u32, 1u32),
        (BOARD_RAM as u32 - 4, 2),
        (SOCKET_BASE_6100, 3),
        (top - 4, 4),
    ] {
        b.write32(pa, v);
        assert_eq!(b.read32(pa), v, "{pa:08x}");
    }
    assert_eq!(
        b.ram_index(SOCKET_BASE_6100 + 8),
        Some(SOCKET_BASE_6100 as usize + 8)
    );
    for pa in [
        BOARD_RAM as u32,
        SOCKET_BASE,
        SOCKET_BASE_6100 - 4,
        top,
        0x17FF_FFF8,
        0x1800_0000,
    ] {
        assert!(b.is_device(pa), "{pa:08x}");
        assert_eq!(b.read8(pa), 0xFF, "{pa:08x}");
    }
    assert_eq!(ppc_core::Bus::ram(b).map(|r| r.len()), Some(144 << 20));
    let rom = vec![0x60; ROM_SIZE];
    assert!(p.load_rom(&rom));
    let state = p.save_state();
    assert!(state.len() < 1 << 20, "{} bytes", state.len());
    let mut q = Pdm::new(Model::Pm6100, 16);
    assert!(q.load_rom(&rom));
    q.load_state(&state).unwrap();
    assert_eq!(q.bus.ram.len(), 144 << 20);
    assert_eq!(q.bus.read32(top - 4), 4);
    assert_eq!(q.bus.read32(BOARD_RAM as u32 - 4), 2);
    // With no SIMMs the board's 8 MB are all there is.
    let b = PdmBus::new(Model::Pm6100, 0);
    assert_eq!(b.ram.len(), BOARD_RAM);
    assert!(b.is_device(SOCKET_BASE_6100));
}

/// Socket n's RAM answers at `0x01000000 + n * 0x04000000`, up to its
/// size; nothing answers between the windows or at the old bank-A alias
/// (`0x10000000`), where the ROM found the first bank a second time and
/// handed the nanokernel the same RAM twice (32 MB stopped at "Welcome to
/// Macintosh").
#[test]
fn each_socket_answers_in_its_own_window() {
    let mut b = PdmBus::new(Model::Pm8100, 24);
    assert_eq!(b.sockets, [16 << 20, 8 << 20]);
    assert_eq!(b.simm_bytes(), 24 << 20);
    assert_eq!(
        b.ram.len(),
        (16 + 16 + 8) << 20,
        "board, hole, socket 0, socket 1"
    );
    let s1 = SOCKET_BASE + SOCKET_STRIDE;
    for (pa, v) in [
        (0u32, 1u32),
        (BOARD_RAM as u32 - 4, 2),
        (SOCKET_BASE, 3),
        (SOCKET_BASE + (16 << 20) - 4, 4),
        (s1, 5),
        (s1 + (8 << 20) - 4, 6),
    ] {
        b.write32(pa, v);
        assert_eq!(b.read32(pa), v, "{pa:08x}");
    }
    // Socket 0 is where it is in `ram`; socket 1 follows it.
    assert_eq!(b.ram_index(SOCKET_BASE), Some(SOCKET_BASE as usize));
    assert_eq!(b.ram_index(s1), Some((32 << 20) as usize));
    assert_eq!(b.ram[32 << 20..(32 << 20) + 4], [0, 0, 0, 5]);
    // The ROM's probes past each bank, the hole, the old alias: nothing.
    for pa in [
        SOCKET_BASE + (16 << 20),
        SOCKET_BASE + (32 << 20) - 8,
        s1 + (8 << 20),
        s1 + (32 << 20) - 8,
        BOARD_RAM as u32,
        0x1000_0000,
        SOCKET_BASE + 4 * SOCKET_STRIDE,
    ] {
        assert!(b.is_device(pa), "{pa:08x}");
        assert_eq!(b.read8(pa), 0xFF, "{pa:08x}");
    }
    // The processor's direct view is the board and socket 0.
    assert_eq!(ppc_core::Bus::ram(&mut b).map(|r| r.len()), Some(32 << 20));
    let b = PdmBus::new(Model::Pm7100, 0);
    assert_eq!(b.ram.len(), BOARD_RAM);
    assert!(b.is_device(SOCKET_BASE) && !b.is_device(0x1000));
}

#[test]
fn the_hmc_control_register_shifts_one_bit_at_a_time() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    // Write 35 bits: bits 29-30 (the RAM configuration) set.
    for n in 0..HMC_BITS {
        b.write8(HMC_BASE, u8::from(n == 29 || n == 30));
    }
    assert_eq!(b.hmc, 3 << 29);
    // A write to +8 starts over; reads shift out the same bits.
    b.write8(HMC_BASE + 8, 0);
    let bits: Vec<u8> = (0..HMC_BITS).map(|_| b.read8(HMC_BASE)).collect();
    assert_eq!(bits.iter().filter(|&&x| x == 1).count(), 2);
    assert_eq!((bits[29], bits[30], bits[31]), (1, 1, 0));
}

#[test]
fn in_68k_mode_amic_latches_each_change_until_cleared() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    let ctrl = AMIC_BASE + amic::INT_CTRL;
    b.write8(ctrl, cpu_int::MODE_68K);
    assert!(!b.irq_pending());
    // VIA2's enable and a SCSI interrupt: the source goes up, latched.
    b.write8(AMIC_BASE + amic::VIA2_IER, 0x80 | via2_int::SCSI_IRQ);
    b.via2_ifr |= via2_int::SCSI_IRQ;
    b.update_via2();
    assert!(b.irq_pending());
    assert_eq!(b.read8(ctrl) & 0x3F, cpu_int::VIA2);
    assert_eq!(
        b.read8(AMIC_BASE + amic::VIA2_IFR),
        0x80 | via2_int::SCSI_IRQ
    );
    // Clearing the latch; the flag cleared at VIA2 is a change, latched
    // again.
    b.write8(ctrl, cpu_int::FLAG | cpu_int::MODE_68K);
    assert!(!b.irq_pending());
    b.write8(AMIC_BASE + amic::VIA2_IFR, 0x80 | via2_int::SCSI_IRQ);
    assert!(b.irq_pending());
    assert_eq!(b.read8(ctrl) & 0x3F, 0);
}

#[test]
fn amics_pulse_on_via1_ca1_comes_sixty_times_a_second() {
    let mut b = PdmBus::new(Model::Pm8100, 0);
    b.write8(AMIC_BASE + amic::INT_CTRL, cpu_int::MODE_68K);
    // VIA1's CA1 enabled.
    b.write8(AMIC_BASE + (14 << 9), 0x80 | IRQ_CA1);
    // A second.
    for _ in 0..Model::Pm8100.instructions_per_second() / 4096 {
        b.advance(4096);
    }
    assert_eq!(b.frames, 59);
    assert!(b.via.ifr & IRQ_CA1 != 0);
    assert!(b.irq_pending());
}

#[test]
fn a_state_round_trips_and_needs_the_same_rom() {
    let mut p = Pdm::new(Model::Pm7100, 8);
    let rom = vec![0x60; ROM_SIZE];
    assert!(p.load_rom(&rom));
    p.bus.write32(0x2000, 0xCAFE_F00D);
    p.bus.write8(HMC_BASE, 1);
    p.cpu.gpr[3] = 42;
    let state = p.save_state();
    assert!(state.starts_with(b"PDM601D"));
    let mut q = Pdm::new(Model::Pm7100, 8);
    assert!(q.load_rom(&rom));
    q.load_state(&state).unwrap();
    assert_eq!(q.bus.read32(0x2000), 0xCAFE_F00D);
    assert_eq!((q.bus.hmc, q.cpu.gpr[3]), (1, 42));
    assert_eq!(q.cpu.model, CpuModel::Ppc601);
    let mut other = Pdm::new(Model::Pm7100, 8);
    assert!(other.load_rom(&vec![0; ROM_SIZE]));
    assert!(other
        .load_state(&state)
        .unwrap_err()
        .contains("different ROM"));
    // One ROM serves all three models: a state does not turn one into
    // another.
    let mut other = Pdm::new(Model::Pm8100, 8);
    assert!(other.load_rom(&rom));
    let before = other.save_state();
    let e = other.load_state(&state).unwrap_err();
    assert!(
        e.contains("state of a Power Macintosh 7100") && e.contains("is a Power Macintosh 8100"),
        "{e}"
    );
    assert!(other.save_state() == before);
}

/// The disks are in the state, on both buses: what the Mac wrote after it
/// was saved is gone again with the RAM that knew of it. (Until 2026-12-26
/// the machine kept its disks as they were, and the Mac OS met a volume
/// newer than its own idea of it: error -127.)
#[test]
fn a_state_brings_back_the_disks_as_they_were() {
    let mut p = Pdm::new(Model::Pm8100, 8);
    let disk = |b: u8| vec![b; 512 * 64];
    p.bus.targets.attach_disk(1, disk(0x11));
    p.bus.targets2.attach_disk(0, disk(0x22));
    let state = p.save_state();
    p.bus.targets.attach_disk(1, disk(0x33));
    p.bus.targets2.attach_disk(0, disk(0x44));
    p.load_state(&state).expect("loads");
    assert!(p.bus.targets.disk_at(1) == Some(&disk(0x11)[..]));
    assert!(p.bus.targets2.disk_at(0) == Some(&disk(0x22)[..]));
}

/// An AMIC register.
fn amic_w(b: &mut PdmBus, off: u32, v: u8) {
    b.write8(AMIC_BASE + off, v);
}

fn amic_r(b: &mut PdmBus, off: u32) -> u8 {
    b.read8(AMIC_BASE + off)
}

#[test]
fn the_video_scans_the_frame_buffer_through_ariels_colours() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    let mut px = Vec::new();
    assert!(b.render(&mut px).is_none(), "blanked at reset");
    // Colours 0x7F (white) and 0xFF (black) through Ariel, auto-increment.
    amic_w(&mut b, amic::ARIEL_INDEX, 0x7F);
    for v in [0xFF, 0xFF, 0xFF, 0, 0, 0] {
        amic_w(&mut b, amic::ARIEL_COLOR, v);
    }
    // The 13" mode at one bit, the frame buffer at 1 MB (VBASE clear).
    amic_w(&mut b, amic::VIDEO_MODE, 6);
    amic_w(&mut b, amic::PIXEL_DEPTH, 0);
    assert_eq!(b.frame_base(), 0x10_0000);
    b.ram[0x10_0000] = 0b1010_0000;
    assert_eq!(b.render(&mut px), Some((640, 480)));
    assert_eq!(&px[..4], &[0, 0xFF_FFFF, 0, 0xFF_FFFF]);
    // Eight bits: the byte is the colour; the frame buffer at 0 with VBASE.
    b.hmc |= 1 << video::HMC_VBASE;
    assert_eq!(b.frame_base(), 0);
    amic_w(&mut b, amic::PIXEL_DEPTH, 3);
    amic_w(&mut b, amic::ARIEL_INDEX, 5);
    for v in [0x12, 0x34, 0x56] {
        amic_w(&mut b, amic::ARIEL_COLOR, v);
    }
    b.ram[1] = 5;
    b.render(&mut px);
    assert_eq!(px[1], 0x12_3456);
    // Reading the colours back.
    amic_w(&mut b, amic::ARIEL_INDEX, 5);
    let back: Vec<u8> = (0..3).map(|_| amic_r(&mut b, amic::ARIEL_COLOR)).collect();
    assert_eq!(back, [0x12, 0x34, 0x56]);
    // Sixteen bits: 5:5:5.
    amic_w(&mut b, amic::PIXEL_DEPTH, 4);
    b.ram[0..2].copy_from_slice(&0x7C00u16.to_be_bytes());
    b.render(&mut px);
    assert_eq!(px[0], 0xFF_0000);
    // The 12" mode, and blanking.
    amic_w(&mut b, amic::VIDEO_MODE, 2);
    assert_eq!(b.render(&mut px), Some((512, 384)));
    amic_w(&mut b, amic::VIDEO_MODE, 0x82);
    assert!(b.render(&mut px).is_none());
}

#[test]
fn the_monitor_sense_lines_answer_for_the_13_inch_display() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    // Nothing driven: the standard code (6) in bits 4-6.
    amic_w(&mut b, amic::MONITOR_ID, 0x07);
    assert_eq!(amic_r(&mut b, amic::MONITOR_ID) >> 4 & 7, 6);
    // Line A (bit 2) driven low: lines B and C give the extended code's
    // top two bits (0x2B: 0b10).
    amic_w(&mut b, amic::MONITOR_ID, 0x03);
    assert_eq!(amic_r(&mut b, amic::MONITOR_ID) >> 4 & 7, 0b010);
}

#[test]
fn the_sound_plays_the_two_buffers_in_turn_and_flags_each() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    amic_w(&mut b, amic::INT_CTRL, cpu_int::MODE_68K);
    // DMA base 0x40000: buffers at 0x50000 and 0x52000, 256 frames each.
    for (k, v) in [0u8, 0x04, 0, 0].into_iter().enumerate() {
        amic_w(&mut b, amic::DMA_BASE + k as u32, v);
    }
    b.ram[0x5_0000..0x5_0400].fill(0x40);
    amic_w(&mut b, sound::BUF_SIZE, 0x01);
    amic_w(&mut b, sound::BUF_SIZE + 1, 0x00);
    // Both buffers' interrupts on; start at 22,050 Hz.
    amic_w(&mut b, sound::OUT_DMA, 0x0C);
    amic_w(&mut b, sound::OUT_CTRL, 0x01);
    assert!(b.sound.playing);
    assert_eq!(b.sound.rate(), 22_050);
    // A twentieth of a second: both buffers played (512 frames at 22 kHz).
    for _ in 0..100 {
        b.advance(33_000);
    }
    assert!(b.sound.buffers >= 2, "{} buffers", b.sound.buffers);
    assert_eq!(amic_r(&mut b, sound::OUT_DMA) & 0xC0, 0xC0);
    assert_eq!(amic_r(&mut b, amic::DMA_IFR_1), 0x02);
    assert!(b.irq_pending());
    assert_ne!(amic_r(&mut b, amic::INT_CTRL) & cpu_int::DMA, 0);
    // The handler clears the flags; the line goes down.
    amic_w(&mut b, sound::OUT_DMA, 0xCC);
    assert_eq!(amic_r(&mut b, amic::DMA_IFR_1), 0);
    // Stopped: it finishes buffer 1 and stops.
    amic_w(&mut b, sound::OUT_CTRL, 0x00);
    for _ in 0..100 {
        b.advance(33_000);
    }
    assert!(!b.sound.playing);
    let mut pcm = Vec::new();
    b.sound.awacs.drain(&mut pcm);
    assert!(pcm.iter().any(|&s| s != 0), "the samples reached the codec");
}

/// A small disk whose block n is all n.
fn disk() -> Vec<u8> {
    let mut img = vec![0u8; 64 * 512];
    for (i, v) in img.iter_mut().enumerate() {
        *v = (i / 512) as u8;
    }
    img
}

#[test]
fn amics_scsi_channel_reads_a_block_into_ram() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    b.targets.attach_disk(0, disk());
    let reg = |n: u32| scsi::SCSI + (n << 4);
    // Select ID 0 with ATN: IDENTIFY, READ(6) block 9.
    amic_w(&mut b, reg(4), 0);
    for v in [0xC0, 0x08, 0, 0, 9, 1, 0] {
        amic_w(&mut b, reg(2), v);
    }
    amic_w(&mut b, reg(3), 0x42);
    assert_ne!(amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI_IRQ, 0);
    assert_eq!(amic_r(&mut b, reg(5)), 0x18);
    // The channel at 0x8000, running from the device; then the chip's
    // DMA transfer of 512 bytes.
    for (k, v) in [0u8, 0, 0x80, 0].into_iter().enumerate() {
        amic_w(&mut b, scsi::DMA_BASE + k as u32, v);
    }
    amic_w(&mut b, scsi::DMA_CTRL, scsi::ctrl::RUN);
    amic_w(&mut b, reg(0), 0x00);
    amic_w(&mut b, reg(1), 0x02);
    amic_w(&mut b, reg(3), 0x90);
    assert!(b.ram[0x8000..0x8200].iter().all(|&v| v == 9));
    assert_eq!(b.scsi.dma.addr, 0x8200);
    assert_eq!(std::mem::take(&mut b.dma_writes), vec![(0x8000, 0x200)]);
    assert_eq!(b.targets.blocks_read, 1);
}

#[test]
fn only_the_8100_has_the_second_scsi_chip() {
    for (model, there) in [(Model::Pm7100, false), (Model::Pm8100, true)] {
        let mut b = PdmBus::new(model, 0);
        b.targets2.attach_disk(2, disk());
        // A bus reset with its interrupt: the chip answers on the 8100.
        amic_w(&mut b, scsi::SCSI2 + 0x30, 0x03);
        let status = amic_r(&mut b, scsi::SCSI2 + 0x40);
        assert_eq!(status & 0x80 != 0, there, "{model:?}");
        assert_eq!(b.unmapped.is_empty(), there, "{model:?}");
    }
}

/// The codec's handshake as the ROM writes it: the first byte (`0x40`),
/// the data (bytes 2 and 1), the first byte again with bit 7 (`0xC0`),
/// then `0x40`. The word reaches the AWACS at the `0xC0`, once.
#[test]
fn a_codec_word_goes_to_the_awacs_when_its_first_byte_has_bit_7() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    // The speaker's attenuation (register 4), 4 steps on each side.
    amic_w(&mut b, sound::SND_CTRL, 0x40);
    amic_w(&mut b, sound::SND_CTRL + 2, 0x04);
    amic_w(&mut b, sound::SND_CTRL + 1, 0x41);
    assert_eq!(b.sound.awacs.codec_writes, 0);
    amic_w(&mut b, sound::SND_CTRL, 0xC0);
    amic_w(&mut b, sound::SND_CTRL, 0x40);
    assert_eq!(b.sound.awacs.codec_writes, 1);
    assert_eq!(b.sound.awacs.regs[4], 0x104);
    // The headphones too, and both outputs are 6 dB down.
    for v in [0x40, 0x04, 0x21, 0xC0, 0x40] {
        let off = match v {
            0x04 => 2,
            0x21 => 1,
            _ => 0,
        };
        amic_w(&mut b, sound::SND_CTRL + off, v);
    }
    assert_eq!(b.sound.awacs.regs[2], 0x104);
    assert_eq!(b.sound.awacs.gain(), [16_423, 16_423]);
}

/// A machine saved while a sound plays half-way through a buffer, with
/// the display set up and the SCSI channel aimed: the state loads into a
/// new machine, saves again to the same bytes, and the sound goes on
/// exactly as it would have.
#[test]
fn a_saved_state_brings_back_the_sound_the_display_and_the_scsi_channel() {
    let mut p = Pdm::new(Model::Pm7100, 8);
    let b = &mut p.bus;
    amic_w(b, amic::INT_CTRL, cpu_int::MODE_68K);
    // The display: 640 x 480 at 8 bits, a colour in Ariel's table.
    amic_w(b, amic::VIDEO_MODE, 6);
    amic_w(b, amic::PIXEL_DEPTH, 3);
    amic_w(b, amic::ARIEL_INDEX, 5);
    for c in [0x12, 0x34, 0x56] {
        amic_w(b, amic::ARIEL_COLOR, c);
    }
    // The SCSI channel aimed at 0x8000.
    for (k, v) in [0u8, 0, 0x80, 0].into_iter().enumerate() {
        amic_w(b, scsi::DMA_BASE + k as u32, v);
    }
    // A ramp in both sound buffers, playing at 22,050 Hz, part-way in.
    for (k, v) in [0u8, 0x04, 0, 0].into_iter().enumerate() {
        amic_w(b, amic::DMA_BASE + k as u32, v);
    }
    for (i, w) in b.ram[0x5_0000..0x5_4000]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .enumerate()
    {
        w.copy_from_slice(&((i as i16).wrapping_mul(97)).to_be_bytes());
    }
    amic_w(b, sound::BUF_SIZE, 0x04);
    amic_w(b, sound::BUF_SIZE + 1, 0x00);
    amic_w(b, sound::OUT_DMA, 0x0C);
    amic_w(b, sound::OUT_CTRL, 0x01);
    for _ in 0..20 {
        b.advance(33_000);
    }
    assert!(b.sound.playing && b.sound.pos > 0);
    p.bus.cuda.pram[0x42] = 0x5A;
    // (What the host has not taken yet is not part of a state.)
    p.drain_audio(&mut Vec::new());
    let state = p.save_state();

    let mut q = Pdm::new(Model::Pm7100, 8);
    q.load_state(&state).expect("the state loads");
    assert_eq!(q.save_state(), state);
    let (s, v) = (&q.bus.sound, &q.bus.video);
    assert!(s.playing);
    assert_eq!((s.buf, s.pos), (p.bus.sound.buf, p.bus.sound.pos));
    assert_eq!((v.mode, v.depth, v.clut[5]), (6, 3, [0x12, 0x34, 0x56]));
    assert_eq!(q.bus.scsi.dma.base, 0x8000);
    assert_eq!(q.bus.cuda.pram[0x42], 0x5A);
    let mut px = Vec::new();
    assert_eq!(q.render_xrgb(&mut px), Some((640, 480)));
    // The same sound from both from here on.
    for _ in 0..40 {
        p.bus.advance(33_000);
        q.bus.advance(33_000);
    }
    let (mut a, mut c) = (Vec::new(), Vec::new());
    p.drain_audio(&mut a);
    q.drain_audio(&mut c);
    assert!(a.len() > 1000 && a.iter().any(|&s| s != 0));
    assert_eq!(a, c);
    assert_eq!(p.bus.sound.buffers, q.bus.sound.buffers);

    // A state is refused by a machine with another ROM.
    let mut other = Pdm::new(Model::Pm7100, 8);
    assert!(other.load_rom(&vec![0; ROM_SIZE]));
    assert!(other.load_state(&state).is_err());
}

/// Selecting an ID nobody answers on Curio's bus, as the ROM's scan does
/// with no disk attached: the 53C94 gives up with a disconnect
/// interrupt, which reaches VIA2's SCSI bit and the processor.
#[test]
fn a_selection_on_an_empty_bus_times_out_with_a_disconnect() {
    let mut b = PdmBus::new(Model::Pm7100, 0);
    amic_w(&mut b, amic::INT_CTRL, cpu_int::MODE_68K);
    amic_w(&mut b, amic::VIA2_IER, 0x80 | via2_int::SCSI_IRQ);
    let reg = |n: u32| scsi::SCSI + (n << 4);
    for id in 0..7u8 {
        // Destination ID, then select with ATN: IDENTIFY and TEST UNIT
        // READY.
        amic_w(&mut b, reg(4), id);
        for v in [0xC0, 0, 0, 0, 0, 0, 0] {
            amic_w(&mut b, reg(2), v);
        }
        amic_w(&mut b, reg(3), 0x42);
        for _ in 0..10 {
            b.advance(1_000);
        }
        assert_ne!(
            amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI_IRQ,
            0,
            "ID {id}"
        );
        assert!(b.irq_pending(), "ID {id}");
        // The interrupt register: disconnect. Reading it clears the
        // interrupt.
        assert_eq!(amic_r(&mut b, reg(5)), 0x20, "ID {id}");
        assert_eq!(
            amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI_IRQ,
            0,
            "ID {id}"
        );
        // Nothing was read and the FIFO was flushed for the next try.
        amic_w(&mut b, reg(3), 0x01);
    }
    assert_eq!(b.targets.blocks_read, 0);
}

/// The 8100's internal bus: the second chip's interrupt is VIA2's bit 6
/// and every ID on an empty bus ends in a disconnect through it (the ROM
/// used to wait for ever after selecting a disk there, its interrupt and
/// DMA request going nowhere).
#[test]
fn the_8100s_internal_bus_interrupts_through_via2_bit_6() {
    let mut b = PdmBus::new(Model::Pm8100, 0);
    amic_w(&mut b, amic::INT_CTRL, cpu_int::MODE_68K);
    amic_w(&mut b, amic::VIA2_IER, 0x80 | via2_int::SCSI2_IRQ);
    let reg = |n: u32| scsi::SCSI2 + (n << 4);
    for id in 0..7u8 {
        amic_w(&mut b, reg(4), id);
        for v in [0xC0, 0, 0, 0, 0, 0, 0] {
            amic_w(&mut b, reg(2), v);
        }
        amic_w(&mut b, reg(3), 0x42);
        for _ in 0..10 {
            b.advance(1_000);
        }
        let ifr = amic_r(&mut b, amic::VIA2_IFR);
        assert_ne!(ifr & via2_int::SCSI2_IRQ, 0, "ID {id}");
        assert_eq!(ifr & via2_int::SCSI_IRQ, 0, "not the first bus's");
        assert!(b.irq_pending(), "ID {id}");
        assert_eq!(amic_r(&mut b, reg(5)), 0x20, "ID {id}: disconnect");
        assert_eq!(amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI2_IRQ, 0);
        amic_w(&mut b, reg(3), 0x01);
    }
    // The first chip's lines are its own.
    assert_eq!(b.targets.blocks_read + b.targets2.blocks_read, 0);
}

/// The ROM's selection on the internal bus: a DMA select without ATN with
/// the command in the FIFO and two bytes through the pseudo-DMA port,
/// whose request is VIA2's bit 2; then the block comes through the second
/// channel (base `+0x32004`, control `+0x32009`) into RAM.
#[test]
fn the_8100s_second_channel_reads_a_block_from_the_internal_bus() {
    let mut b = PdmBus::new(Model::Pm8100, 0);
    b.targets2.attach_disk(0, disk());
    let reg = |n: u32| scsi::SCSI2 + (n << 4);
    amic_w(&mut b, reg(4), 0);
    amic_w(&mut b, reg(0), 2);
    amic_w(&mut b, reg(1), 0);
    amic_w(&mut b, reg(3), 0xC1);
    // READ (6) of block 9: four bytes in the FIFO, the last two by DMA.
    for v in [0x08, 0, 0, 9] {
        amic_w(&mut b, reg(2), v);
    }
    assert_ne!(amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI2_DRQ, 0);
    amic_w(&mut b, scsi::SCSI2 + scsi::PSEUDO_DMA, 1);
    amic_w(&mut b, scsi::SCSI2 + scsi::PSEUDO_DMA, 0);
    assert_ne!(amic_r(&mut b, amic::VIA2_IFR) & via2_int::SCSI2_IRQ, 0);
    assert_eq!(
        amic_r(&mut b, reg(5)),
        0x18,
        "function complete, bus service"
    );
    for (k, v) in [0u8, 0, 0x80, 0].into_iter().enumerate() {
        amic_w(&mut b, scsi::DMA2_BASE + k as u32, v);
    }
    amic_w(&mut b, scsi::DMA2_CTRL, scsi::ctrl::RUN);
    assert_eq!(amic_r(&mut b, scsi::DMA2_CTRL), scsi::ctrl::RUN);
    amic_w(&mut b, reg(0), 0x00);
    amic_w(&mut b, reg(1), 0x02);
    amic_w(&mut b, reg(3), 0x90);
    assert!(b.ram[0x8000..0x8200].iter().all(|&v| v == 9));
    assert_eq!(b.scsi.dma2.addr, 0x8200);
    assert_eq!(b.scsi.dma.addr, 0, "the first channel stayed put");
    assert_eq!(std::mem::take(&mut b.dma_writes), vec![(0x8000, 0x200)]);
    assert_eq!(b.targets2.blocks_read, 1);
    // The 7100 has neither the chip nor its channel.
    let mut b = PdmBus::new(Model::Pm7100, 0);
    amic_w(&mut b, scsi::DMA2_CTRL, scsi::ctrl::RUN);
    assert_eq!(b.scsi.dma2.stat, 0);
}

/// A tenth of a second by the instruction count is a tenth by the 601's
/// real-time clock and by the display on every model (until 2026-12-26 a
/// tick was a whole number of instructions and the clock 4 to 7% slow),
/// and a state saved with the old divider goes on at the right rate.
#[test]
fn the_clocks_agree_on_every_model() {
    for model in [Model::Pm6100, Model::Pm7100, Model::Pm8100] {
        let mut p = Pdm::new(model, 0);
        // A branch to itself, in ROM.
        let mut rom = vec![0; ROM_SIZE];
        rom[0x100..0x104].copy_from_slice(&0x4800_0000u32.to_be_bytes());
        assert!(p.load_rom(&rom));
        p.cpu.pc = ROM_BASE + 0x100;
        p.run(model.instructions_per_second() / 10);
        let ticks = ppc_core::RTC_601_HZ / 10;
        assert!(p.cpu.tb.abs_diff(ticks) <= 1, "{model:?}: {}", p.cpu.tb);
        assert!((5..=7).contains(&p.bus.frames), "{}", p.bus.frames);
        let rate = (p.cpu.tb_step, p.cpu.tb_div);
        assert_eq!(rate, model.time_base());
        p.cpu.tb_div = 8;
        let state = p.save_state();
        p.load_state(&state).unwrap();
        assert_eq!((p.cpu.tb_step, p.cpu.tb_div), rate);
        p.reset();
        assert_eq!((p.cpu.tb_step, p.cpu.tb_div), rate);
    }
}

/// How the ROM finds the bus clock: uncached reads of RAM (address 0 in a
/// memory-forced I/O segment) take a bus clock more while the HMC's bit 8
/// is clear. Reads the cache serves, and those with the bit set, take no
/// longer than any instruction. The interpreter and compiled code.
#[test]
fn uncached_reads_wait_a_bus_clock_with_the_hmcs_slower_timing() {
    const READS: u64 = 1024;
    for jit in [false, true] {
        let time = |forced: bool, fast: bool| {
            let mut p = Pdm::new(Model::Pm6100, 0);
            p.cpu.use_jit = jit;
            // lwz r3,0(0) and a bdnz back to it.
            let mut rom = vec![0; ROM_SIZE];
            rom[0x100..0x108].copy_from_slice(&[0x80, 0x60, 0, 0, 0x42, 0, 0xFF, 0xFC]);
            assert!(p.load_rom(&rom));
            p.bus.hmc = u64::from(fast) << HMC_FAST_READ;
            p.cpu.sr[0] = if forced { 0x87F0_0000 } else { 0 };
            // The ROM's own segment, uncached too (as the start-up has it),
            // and RAM through BAT 0 when segment 0 is an ordinary one.
            p.cpu.sr[4] = 0x87F0_0004;
            (p.cpu.ibat[0], p.cpu.dbat[0]) = ([0, 0x7F], [0, 0x7F]);
            p.cpu.msr = 0x30;
            p.cpu.ctr = READS as u32;
            p.cpu.pc = ROM_BASE + 0x100;
            p.run(2 * READS);
            assert_eq!((p.cpu.ctr, p.cpu.pc), (0, ROM_BASE + 0x108), "jit {jit}");
            p.cpu.tb
        };
        let plain = time(true, true);
        assert_eq!(time(false, false), plain, "jit {jit}: through the cache");
        // A bus clock is two of the processor's: 2,048 cycles at 60 MHz.
        let extra = time(true, false) - plain;
        let ticks = READS * 2 * ppc_core::RTC_601_HZ / 60_000_000;
        assert!(extra.abs_diff(ticks) <= 1, "jit {jit}: {extra} ticks");
    }
}

/// A step ends at the vertical blank, with its interrupt not yet taken,
/// wherever the machine was in the frame before, and stays there.
#[test]
fn a_frame_ends_at_the_vertical_blank() {
    for model in [Model::Pm6100, Model::Pm7100, Model::Pm8100] {
        let mut p = Pdm::new(model, 0);
        // A branch to itself, in ROM, and the display on.
        let mut rom = vec![0; ROM_SIZE];
        rom[0x100..0x104].copy_from_slice(&0x4800_0000u32.to_be_bytes());
        assert!(p.load_rom(&rom));
        p.cpu.pc = ROM_BASE + 0x100;
        p.bus.video.mode = 6;
        p.run(model.instructions_per_second() / 60 * 13 / 10);
        for frame in 2..14 {
            p.bus.via2_slot_ifr |= slot_int::VBL;
            p.step_frame();
            assert_eq!(p.bus.frames, frame, "{model:?}");
            assert_eq!(p.bus.via2_slot_ifr & slot_int::VBL, 0, "the blank");
            // Within the instructions run at a time (under 40 VIA cycles).
            assert!(p.bus.frame_accum < 40, "{model:?}: {}", p.bus.frame_accum);
        }
    }
}

/// Code runs compiled from the ROM at either address: the processor starts
/// at the upper one, and the Mac OS runs from the lower.
#[test]
fn the_rom_runs_compiled_from_both_its_addresses() {
    for base in [ROM_BASE, ROM_MIRROR] {
        for reset in [false, true] {
            let mut p = Pdm::new(Model::Pm6100, 0);
            // A branch to itself.
            let mut rom = vec![0; ROM_SIZE];
            rom[0x100..0x104].copy_from_slice(&0x4800_0000u32.to_be_bytes());
            assert!(p.load_rom(&rom));
            if reset {
                p.reset();
            }
            p.cpu.pc = base + 0x100;
            p.run(100_000);
            // (No counters where there is no JIT.)
            if let Some(s) = p.cpu.jit_stats() {
                assert!(s[2] > 90_000, "{base:08X}, reset {reset}: {s:?}");
            }
        }
    }
}
