//! Sound through Grand Central's registers: the AWACS codec at `+0x14000`
//! and its DBDMA channels 8 (output) and 9 (input) with their interrupt
//! lines, as the Mac OS's driver reaches them.

use super::*;
use mac_devices::dbdma::{cmd, reg as dreg, status};
use mac_devices::screamer::{codec, control, reg, status as cstatus};
use sound::{AWACS, IN_DMA, OUT_DMA};

/// What `stwbrx` of `v` puts on the bus: the word with its bytes swapped.
fn le(v: u32) -> u32 {
    v.swap_bytes()
}

fn awacs_w(bus: &mut TntBus, r: u32, v: u32) {
    bus.write32(GC_BASE + AWACS + r, le(v));
}

fn awacs_r(bus: &mut TntBus, r: u32) -> u32 {
    le(bus.read32(GC_BASE + AWACS + r))
}

/// A codec command: register `n` takes `data`.
fn codec_w(bus: &mut TntBus, n: u32, data: u32) {
    awacs_w(bus, reg::CODEC_CONTROL, n << codec::ADDR_SHIFT | data);
}

fn dma_w(bus: &mut TntBus, channel: u32, r: u32, v: u32) {
    bus.write32(GC_BASE + channel + r, le(v));
}

fn dma_r(bus: &mut TntBus, channel: u32, r: u32) -> u32 {
    le(bus.read32(GC_BASE + channel + r))
}

/// Start a channel at the descriptors at `at`, as the driver does.
fn dma_start(bus: &mut TntBus, channel: u32, at: u32) {
    dma_w(bus, channel, dreg::CONTROL, 0xFFFF_0000);
    dma_w(bus, channel, dreg::COMMAND_PTR_LO, at);
    dma_w(bus, channel, dreg::CONTROL, 0xC800_8000);
}

/// A descriptor in RAM (little-endian fields).
fn desc(bus: &mut TntBus, at: usize, command: u16, req: u16, address: u32) {
    let ram = &mut bus.ram;
    ram[at..at + 2].copy_from_slice(&req.to_le_bytes());
    ram[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
    ram[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
    ram[at + 8..at + 16].fill(0);
}

/// Interrupt when the descriptor is done.
const INT_ALWAYS: u16 = 3 << 4;

fn line(bus: &TntBus, n: u32) -> bool {
    bus.int_level & 1 << n != 0
}

/// Acknowledge Grand Central input `n`, as the driver does.
fn ack(bus: &mut TntBus, n: u32) {
    bus.write32(GC_BASE + 0x28, le(1 << n));
}

/// `frames` frames of big-endian stereo at `at`: left `l`, right `r`.
fn samples(bus: &mut TntBus, at: usize, frames: usize, l: i16, r: i16) {
    for f in 0..frames {
        let p = at + 4 * f;
        bus.ram[p..p + 2].copy_from_slice(&l.to_be_bytes());
        bus.ram[p + 2..p + 4].copy_from_slice(&r.to_be_bytes());
    }
}

/// One buffer of `frames` frames at 0x8000, interrupt when done, then a
/// STOP: the program at 0x1000.
fn one_buffer(bus: &mut TntBus, frames: u16) {
    desc(
        bus,
        0x1000,
        cmd::OUTPUT_LAST << 12 | INT_ALWAYS,
        4 * frames,
        0x8000,
    );
    desc(bus, 0x1010, cmd::STOP << 12, 0, 0);
}

/// Instructions that last `frames` frames at `rate` (at 120 MIPS).
fn instructions(frames: u64, rate: u64) -> u64 {
    frames * u64::from(REAL_MIPS) * 1_000_000 / rate
}

/// Run until the output channel stops (or `limit` instructions), in small
/// steps; returns whether the interrupt line went up on the way.
fn play_out(bus: &mut TntBus, limit: u64) -> bool {
    let mut raised = false;
    let mut ran = 0;
    while bus.sound.out_dma.running() && ran < limit {
        bus.advance(5_000);
        ran += 5_000;
        raised |= line(bus, irq::SOUND_OUT_DMA);
    }
    raised
}

/// Codec ready to play: 44,100 Hz, outputs unmuted and unattenuated.
fn loud_codec(bus: &mut TntBus) {
    awacs_w(bus, reg::SOUND_CONTROL, 0);
    codec_w(bus, 1, 0);
    codec_w(bus, 2, 0);
    codec_w(bus, 4, 0);
}

#[test]
fn the_codec_answers_at_grand_centrals_sound_cell() {
    let mut bus = TntBus::new(8);
    let st = awacs_r(&mut bus, reg::CODEC_STATUS);
    assert_ne!(st & cstatus::VALID, 0);
    assert_eq!(st >> 12 & 15, 2, "revision 2: an AWACS");
    assert_eq!(st >> 8 & 15, 1, "manufacturer");
    // A codec command lands at once and never reads back busy.
    codec_w(&mut bus, 4, 0x38E);
    assert_eq!(bus.sound.awacs.regs[4], 0x38E);
    let cc = awacs_r(&mut bus, reg::CODEC_CONTROL);
    assert_eq!(cc & codec::BUSY, 0);
    assert_eq!(cc & codec::DATA, 0x38E);
    assert_eq!(bus.sound.awacs.codec_writes, 1);
    // The rate field of SOUND_CONTROL: the chime's 0x200 is 22,050 Hz.
    awacs_w(&mut bus, reg::SOUND_CONTROL, 0x200);
    assert_eq!(awacs_r(&mut bus, reg::SOUND_CONTROL), 0x200);
    assert_eq!(bus.sound.awacs.rate(), 22_050);
    awacs_w(&mut bus, reg::SOUND_CONTROL, 5 << control::RATE_SHIFT);
    assert_eq!(bus.sound.awacs.rate(), 11_025);
    // The two channels' registers: idle.
    assert_eq!(dma_r(&mut bus, OUT_DMA, dreg::STATUS), 0);
    assert_eq!(dma_r(&mut bus, IN_DMA, dreg::STATUS), 0);
}

#[test]
fn channel_8_plays_a_buffer_from_ram_and_interrupts_on_input_8() {
    let mut bus = TntBus::new(8);
    bus.write32(GC_BASE + 0x24, le(1 << irq::SOUND_OUT_DMA));
    loud_codec(&mut bus);
    samples(&mut bus, 0x8000, 1000, 0x1000, -0x2000);
    one_buffer(&mut bus, 1000);
    let mut pcm = Vec::new();
    bus.sound.awacs.drain(&mut pcm);
    pcm.clear();
    dma_start(&mut bus, OUT_DMA, 0x1000);
    assert!(bus.sound.out_dma.running());
    assert_ne!(dma_r(&mut bus, OUT_DMA, dreg::STATUS) & status::ACTIVE, 0);
    // Half way through: about half the frames played, no interrupt yet.
    bus.advance(instructions(500, 44_100) as u32);
    let half = bus.sound.awacs.frames_played;
    assert!((450..=550).contains(&half), "{half} frames");
    assert!(!line(&bus, irq::SOUND_OUT_DMA));
    // To the end: the channel stops at the STOP and the descriptor's
    // completion raised input 8, which stays up until the driver
    // acknowledges it (a clear-all leaves it).
    assert!(play_out(&mut bus, 10_000_000));
    assert_eq!(bus.sound.awacs.frames_played, 1000);
    assert!(line(&bus, irq::SOUND_OUT_DMA));
    assert!(bus.irq_pending());
    bus.write32(GC_BASE + 0x28, le(0x8000_0000));
    assert!(
        line(&bus, irq::SOUND_OUT_DMA),
        "a clear-all keeps the level"
    );
    ack(&mut bus, irq::SOUND_OUT_DMA);
    assert!(!line(&bus, irq::SOUND_OUT_DMA));
    assert!(!bus.irq_pending());
    // The descriptor was written back: done, nothing left over.
    let xfer = u16::from_le_bytes([bus.ram[0x100E], bus.ram[0x100F]]);
    assert_ne!(u32::from(xfer) & status::RUN, 0);
    assert_eq!(u16::from_le_bytes([bus.ram[0x100C], bus.ram[0x100D]]), 0);
    // The host heard the samples, left and right, at 44,100 Hz.
    bus.sound.awacs.drain(&mut pcm);
    let both = pcm
        .chunks(2)
        .filter(|f| f[0] == 0x1000 && f[1] == -0x2000)
        .count();
    assert!(both >= 990, "{both} frames as written");
    // Stopped, the codec hands the host silence.
    pcm.clear();
    bus.advance(instructions(100, 44_100) as u32);
    bus.sound.awacs.drain(&mut pcm);
    assert!(pcm.len() >= 180 && pcm.iter().all(|&s| s == 0));
}

#[test]
fn the_rate_sets_the_pace_and_the_codec_attenuates_and_mutes() {
    // Peak of a buffer played with the codec as `set` leaves it, and the
    // instructions it took.
    fn play(set: impl Fn(&mut TntBus)) -> (i16, u64) {
        let mut bus = TntBus::new(8);
        loud_codec(&mut bus);
        set(&mut bus);
        samples(&mut bus, 0x8000, 441, 0x4000, 0x4000);
        one_buffer(&mut bus, 441);
        dma_start(&mut bus, OUT_DMA, 0x1000);
        let mut ran = 0;
        while bus.sound.out_dma.running() {
            bus.advance(1_000);
            ran += 1_000;
        }
        let mut pcm = Vec::new();
        bus.sound.awacs.drain(&mut pcm);
        (pcm.iter().map(|s| s.abs()).max().unwrap(), ran)
    }
    // 441 frames are 10 ms at 44,100 Hz and 20 ms at 22,050 Hz.
    let (full, fast) = play(|_| {});
    assert_eq!(full, 0x4000);
    let (_, slow) = play(|b| awacs_w(b, reg::SOUND_CONTROL, 0x200));
    let us = |n: u64| n / u64::from(REAL_MIPS);
    assert!((9_900..10_200).contains(&us(fast)), "{} us", us(fast));
    assert!((19_800..20_300).contains(&us(slow)), "{} us", us(slow));
    // 14 steps of 1.5 dB on both outputs (the chime's 0x38E): 21 dB down.
    let (soft, _) = play(|b| {
        codec_w(b, 2, 0x38E);
        codec_w(b, 4, 0x38E);
    });
    assert_eq!(i32::from(soft), 0x4000 * 2920 / 32768);
    // One output muted: the other still plays; both muted: silence.
    let (one, _) = play(|b| codec_w(b, 1, u32::from(codec::SPEAKER_MUTE)));
    assert_eq!(one, 0x4000);
    let both = u32::from(codec::SPEAKER_MUTE | codec::HEADPHONE_MUTE);
    let (mute, _) = play(|b| codec_w(b, 1, both));
    assert_eq!(mute, 0);
}

#[test]
fn channel_9_records_from_the_codec_and_interrupts_on_input_9() {
    let mut bus = TntBus::new(8);
    awacs_w(&mut bus, reg::SOUND_CONTROL, 0);
    bus.ram[0x9000..0x9000 + 400].fill(0x55);
    desc(
        &mut bus,
        0x2000,
        cmd::INPUT_LAST << 12 | INT_ALWAYS,
        400,
        0x9000,
    );
    desc(&mut bus, 0x2010, cmd::STOP << 12, 0, 0);
    dma_start(&mut bus, IN_DMA, 0x2000);
    let mut raised = false;
    for _ in 0..200 {
        bus.advance(5_000);
        raised |= line(&bus, irq::SOUND_IN_DMA);
    }
    assert!(!bus.sound.in_dma.running(), "the buffer filled");
    assert!(raised);
    // Nothing is plugged into the input: 100 frames of silence.
    assert!(bus.ram[0x9000..0x9000 + 400].iter().all(|&b| b == 0));
    ack(&mut bus, irq::SOUND_IN_DMA);
    assert!(!line(&bus, irq::SOUND_IN_DMA));
}

#[test]
fn a_state_saved_mid_sound_plays_the_rest() {
    let mut m = Pm8500::new(8);
    let bus = &mut m.bus;
    bus.write32(GC_BASE + 0x24, le(1 << irq::SOUND_OUT_DMA));
    loud_codec(bus);
    codec_w(bus, 4, 0x105);
    awacs_w(bus, reg::SOUND_CONTROL, 0x200);
    samples(bus, 0x8000, 2000, 0x0800, 0x0800);
    one_buffer(bus, 2000);
    dma_start(bus, OUT_DMA, 0x1000);
    bus.advance(instructions(1000, 22_050) as u32);
    let before = bus.sound.awacs.frames_played;
    assert!((900..1100).contains(&before), "{before}");
    let state = m.save_state();

    let mut n = Pm8500::new(8);
    n.load_state(&state).expect("loads");
    let bus = &mut n.bus;
    assert_eq!(bus.sound.awacs.regs[4], 0x105);
    assert_eq!(bus.sound.awacs.rate(), 22_050);
    assert_eq!(bus.sound.awacs.read(reg::CODEC_STATUS) >> 12 & 15, 2);
    assert!(bus.sound.out_dma.running());
    assert!(play_out(bus, 100_000_000));
    assert_eq!(bus.sound.awacs.frames_played, 2000);
}
