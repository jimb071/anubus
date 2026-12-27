//! The two SCSI buses through Grand Central's registers: MESH and the 53C94
//! with their DBDMA channels and interrupt lines, as the ROM's drivers
//! reach them.

use super::*;
use mac_devices::dbdma::{cmd, reg as dreg, status};
use mac_devices::mesh::{seq, EXC_PHASE_MISMATCH, EXC_SEL_TIMEOUT, INT_CMD_DONE, INT_EXCEPTION};
use scsi::{CURIO, CURIO_DMA, CURIO_DREQ, MESH, MESH_DMA};

/// What `stwbrx` of `v` puts on the bus: the word with its bytes swapped.
fn le(v: u32) -> u32 {
    v.swap_bytes()
}

fn mesh_w(bus: &mut TntBus, reg: u32, v: u8) {
    bus.write8(GC_BASE + MESH + 16 * reg, v);
}

fn mesh_r(bus: &mut TntBus, reg: u32) -> u8 {
    bus.read8(GC_BASE + MESH + 16 * reg)
}

fn curio_w(bus: &mut TntBus, reg: u32, v: u8) {
    bus.write8(GC_BASE + CURIO + 16 * reg, v);
}

fn curio_r(bus: &mut TntBus, reg: u32) -> u8 {
    bus.read8(GC_BASE + CURIO + 16 * reg)
}

/// A DBDMA channel register, little-endian as the drivers write it.
fn dma_w(bus: &mut TntBus, channel: u32, reg: u32, v: u32) {
    bus.write32(GC_BASE + channel + reg, le(v));
}

fn dma_r(bus: &mut TntBus, channel: u32, reg: u32) -> u32 {
    le(bus.read32(GC_BASE + channel + reg))
}

/// Start a channel at the descriptors at `at`.
fn dma_start(bus: &mut TntBus, channel: u32, at: u32) {
    dma_w(bus, channel, dreg::CONTROL, status::RUN << 16);
    dma_w(bus, channel, dreg::COMMAND_PTR_LO, at);
    dma_w(bus, channel, dreg::CONTROL, status::RUN << 16 | status::RUN);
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

/// A 64-block disk whose bytes tell their block and offset apart.
fn image() -> Vec<u8> {
    (0..64 * 512).map(|i| (i / 512 * 3 + i % 7) as u8).collect()
}

fn line(bus: &TntBus, n: u32) -> bool {
    bus.int_level & 1 << n != 0
}

/// MESH: wait for its interrupt register, return (interrupt, exception)
/// and acknowledge them.
fn mesh_wait(bus: &mut TntBus) -> (u8, u8) {
    for _ in 0..2000 {
        if mesh_r(bus, 10) != 0 {
            break;
        }
        bus.advance(1000);
    }
    let r = (mesh_r(bus, 10), mesh_r(bus, 7));
    mesh_w(bus, 10, 0xFF);
    r
}

/// MESH's bus phase once REQ is back after a phase.
fn mesh_phase(bus: &mut TntBus) -> u8 {
    mesh_r(bus, 4);
    mesh_r(bus, 4) & 7
}

/// MESH: select `id` without ATN and send `cdb` through the FIFO.
fn mesh_command(bus: &mut TntBus, id: u8, cdb: &[u8]) {
    mesh_w(bus, 12, id);
    mesh_w(bus, 3, seq::ARBITRATE);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    mesh_w(bus, 3, seq::SELECT);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    assert_eq!(mesh_phase(bus), 2, "command phase");
    for &b in cdb {
        mesh_w(bus, 2, b);
    }
    mesh_w(bus, 0, cdb.len() as u8);
    mesh_w(bus, 1, 0);
    mesh_w(bus, 3, seq::COMMAND);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
}

/// MESH: `n` bytes of data in through the FIFO.
fn mesh_pio_in(bus: &mut TntBus, n: usize) -> Vec<u8> {
    assert_eq!(mesh_phase(bus), 1, "data in");
    mesh_w(bus, 0, n as u8);
    mesh_w(bus, 1, (n >> 8) as u8);
    mesh_w(bus, 3, seq::DATA_IN);
    let mut data = Vec::new();
    while data.len() < n {
        assert!(mesh_r(bus, 6) > 0, "bytes in the FIFO");
        data.push(mesh_r(bus, 2));
    }
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    data
}

/// MESH: the status and message phases, then bus free; the status byte.
fn mesh_finish(bus: &mut TntBus) -> u8 {
    assert_eq!(mesh_phase(bus), 3, "status");
    mesh_w(bus, 0, 1);
    mesh_w(bus, 3, seq::STATUS);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    let status = mesh_r(bus, 2);
    mesh_w(bus, 0, 1);
    mesh_w(bus, 3, seq::MSG_IN);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    assert_eq!(mesh_r(bus, 2), 0, "COMMAND COMPLETE");
    mesh_w(bus, 3, seq::BUS_FREE);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    status
}

/// The 53C94: select `id` with ATN (IDENTIFY and `cdb` from the FIFO);
/// returns the interrupt register.
fn curio_command(bus: &mut TntBus, id: u8, cdb: &[u8]) -> u8 {
    curio_w(bus, 4, id);
    curio_w(bus, 2, 0x80);
    for &b in cdb {
        curio_w(bus, 2, b);
    }
    curio_w(bus, 3, 0x42);
    curio_r(bus, 5)
}

/// The 53C94: `n` bytes of data in by programmed I/O, a Transfer
/// Information command a byte.
fn curio_pio_in(bus: &mut TntBus, n: usize) -> Vec<u8> {
    (0..n)
        .map(|_| {
            assert_eq!(curio_r(bus, 4) & 7, 1, "data in");
            curio_w(bus, 3, 0x10);
            assert_eq!(curio_r(bus, 5) & 0x10, 0x10, "bus service");
            curio_r(bus, 2)
        })
        .collect()
}

/// The 53C94: status and message (Initiator Command Complete, Message
/// Accepted); the status byte.
fn curio_finish(bus: &mut TntBus) -> u8 {
    curio_w(bus, 3, 0x11);
    assert_eq!(curio_r(bus, 5), 0x08, "function complete");
    let (status, message) = (curio_r(bus, 2), curio_r(bus, 2));
    assert_eq!(message, 0, "COMMAND COMPLETE");
    curio_w(bus, 3, 0x12);
    assert_eq!(curio_r(bus, 5), 0x20, "disconnected");
    status
}

/// No target on either bus: MESH's selection times out with an exception
/// and the 53C94's with a disconnect, each on its own Grand Central line
/// (13 and 12), so the SCSI Manager moves on to the next ID.
#[test]
fn selections_on_the_empty_buses_time_out() {
    let mut bus = TntBus::new(8);
    bus.write32(GC_BASE + 0x24, le(1 << irq::MESH | 1 << irq::CURIO));
    mesh_w(&mut bus, 3, seq::RESET_MESH);
    mesh_w(&mut bus, 10, 0xFF);
    mesh_w(&mut bus, 9, 7);
    mesh_w(&mut bus, 11, 7);
    mesh_w(&mut bus, 12, 2);
    mesh_w(&mut bus, 3, seq::ARBITRATE);
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    bus.write32(GC_BASE + 0x28, le(0x8000_0000));
    mesh_w(&mut bus, 3, seq::SELECT | seq::ATN);
    bus.advance(100);
    assert!(!line(&bus, irq::MESH), "the time-out takes a while");
    for _ in 0..2000 {
        if line(&bus, irq::MESH) {
            break;
        }
        bus.advance(1000);
    }
    assert!(line(&bus, irq::MESH) && bus.irq_pending());
    assert_eq!(mesh_r(&mut bus, 10), INT_EXCEPTION);
    assert_eq!(mesh_r(&mut bus, 7), EXC_SEL_TIMEOUT);
    mesh_w(&mut bus, 10, 0xFF);
    assert!(!line(&bus, irq::MESH));
    assert_eq!(bus.scsi.mesh.timeouts[2], 1);

    // The ROM's probe of the external bus: READ (6) of block 0 at ID 6.
    let int = curio_command(&mut bus, 6, &[0x08, 0, 0, 0, 1, 0]);
    assert_eq!(int, 0x20, "disconnect: nobody answered");
    assert!(
        !line(&bus, irq::CURIO),
        "reading the interrupt register clears it"
    );
    curio_w(&mut bus, 4, 5);
    curio_w(&mut bus, 3, 0x42);
    assert!(line(&bus, irq::CURIO));
    assert_eq!(curio_r(&mut bus, 4) & 0x80, 0x80, "interrupt in the status");
    curio_r(&mut bus, 5);
    assert!(!line(&bus, irq::CURIO));
}

/// A disk on MESH answers INQUIRY and READ CAPACITY through the FIFO, then
/// READ (10) and WRITE (10) through DBDMA channel 10, whose descriptor
/// interrupt is Grand Central's line 10.
#[test]
fn mesh_reads_and_writes_a_disk_through_its_dbdma_channel() {
    let mut bus = TntBus::new(8);
    bus.internal.attach_disk(0, image());
    mesh_w(&mut bus, 3, seq::RESET_MESH);
    mesh_w(&mut bus, 10, 0xFF);

    mesh_command(&mut bus, 0, &[0x12, 0, 0, 0, 36, 0]);
    let inquiry = mesh_pio_in(&mut bus, 36);
    assert_eq!(inquiry[0], 0, "a direct-access device");
    assert_eq!(mesh_finish(&mut bus), 0);
    mesh_command(&mut bus, 0, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let cap = mesh_pio_in(&mut bus, 8);
    assert_eq!(cap, [0, 0, 0, 63, 0, 0, 2, 0], "last block 63, 512 bytes");
    assert_eq!(mesh_finish(&mut bus), 0);

    // READ (10): blocks 2 and 3 into RAM at 0x4000, by DMA.
    bus.write32(GC_BASE + 0x24, le(1 << irq::MESH_DMA));
    desc(
        &mut bus,
        0x1000,
        cmd::INPUT_LAST << 12 | INT_ALWAYS,
        1024,
        0x4000,
    );
    desc(&mut bus, 0x1010, cmd::STOP << 12, 0, 0);
    mesh_command(&mut bus, 0, &[0x28, 0, 0, 0, 0, 2, 0, 0, 2, 0]);
    assert_eq!(mesh_phase(&mut bus), 1);
    dma_start(&mut bus, MESH_DMA, 0x1000);
    mesh_w(&mut bus, 0, 0);
    mesh_w(&mut bus, 1, 4);
    mesh_w(&mut bus, 3, seq::DATA_IN | seq::DMA);
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    assert_eq!(bus.ram[0x4000..0x4400], image()[2 * 512..4 * 512]);
    assert!(line(&bus, irq::MESH_DMA) && bus.irq_pending());
    assert_eq!(bus.take_dma_writes().first(), Some(&(0x4000, 0x4400)));
    // The descriptor's residual count and status.
    assert_eq!(bus.ram[0x100C..0x100E], [0, 0]);
    assert_eq!(mesh_finish(&mut bus), 0);
    // Stopping the channel drops its interrupt.
    dma_w(&mut bus, MESH_DMA, dreg::CONTROL, status::RUN << 16);
    assert!(!line(&bus, irq::MESH_DMA));
    assert_eq!(dma_r(&mut bus, MESH_DMA, dreg::STATUS) & status::ACTIVE, 0);

    // WRITE (10): one block from RAM to block 9.
    let block: Vec<u8> = (0..512).map(|i| (i * 5) as u8).collect();
    bus.ram[0x6000..0x6200].copy_from_slice(&block);
    desc(&mut bus, 0x1000, cmd::OUTPUT_LAST << 12, 512, 0x6000);
    desc(&mut bus, 0x1010, cmd::STOP << 12, 0, 0);
    mesh_command(&mut bus, 0, &[0x2A, 0, 0, 0, 0, 9, 0, 0, 1, 0]);
    assert_eq!(mesh_phase(&mut bus), 0, "data out");
    dma_start(&mut bus, MESH_DMA, 0x1000);
    mesh_w(&mut bus, 0, 0);
    mesh_w(&mut bus, 1, 2);
    mesh_w(&mut bus, 3, seq::DATA_OUT | seq::DMA);
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    assert_eq!(mesh_finish(&mut bus), 0);
    assert_eq!(
        bus.internal.disk_at(0).unwrap()[9 * 512..10 * 512],
        block[..]
    );
    assert_eq!(bus.scsi.mesh.scsi_commands[0], 4);
    assert_eq!(bus.scsi.mesh_dma.descriptors, 2, "STOPs not counted");

    // A phase command the target does not want is a phase mismatch.
    mesh_command(&mut bus, 0, &[0, 0, 0, 0, 0, 0]);
    mesh_w(&mut bus, 0, 4);
    mesh_w(&mut bus, 3, seq::DATA_IN);
    assert_eq!(mesh_wait(&mut bus), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
    assert_eq!(mesh_finish(&mut bus), 0);
}

/// A driver that starts a channel's next program from the interrupt of the
/// one before, without clearing RUN, gets an interrupt for that one too,
/// though the first one's pulse is still up. (Until 2026-12-27 the second
/// was lost, on all four channels.)
#[test]
fn a_second_program_interrupts_again_within_the_first_ones_pulse() {
    for (channel, n) in [
        (MESH_DMA, irq::MESH_DMA),
        (CURIO_DMA, irq::CURIO_DMA),
        (crate::sound::OUT_DMA, irq::SOUND_OUT_DMA),
        (crate::sound::IN_DMA, irq::SOUND_IN_DMA),
    ] {
        let mut bus = TntBus::new(8);
        bus.write32(GC_BASE + 0x24, le(1 << n));
        for at in [0x1000, 0x1100] {
            desc(&mut bus, at, cmd::NOP << 12 | INT_ALWAYS, 0, 0);
            desc(&mut bus, at + 0x10, cmd::STOP << 12, 0, 0);
        }
        let go = |bus: &mut TntBus, at: u32| {
            dma_w(bus, channel, dreg::COMMAND_PTR_LO, at);
            let run = status::RUN | status::WAKE;
            dma_w(bus, channel, dreg::CONTROL, run << 16 | run);
        };
        go(&mut bus, 0x1000);
        assert!(line(&bus, n) && bus.irq_pending(), "input {n}");
        // Every event cleared, as the nanokernel does: the level stays.
        bus.write32(GC_BASE + 0x28, le(0x8000_0000));
        assert!(line(&bus, n) && !bus.irq_pending(), "input {n}");
        go(&mut bus, 0x1100);
        assert!(line(&bus, n) && bus.irq_pending(), "input {n}, again");
        // One interrupt each: nothing more comes while the pulse lasts.
        bus.write32(GC_BASE + 0x28, le(0x8000_0000));
        bus.advance(100_000);
        assert!(!line(&bus, n) && !bus.irq_pending(), "input {n}, over");
    }
}

/// A disk on the 53C94: INQUIRY and READ CAPACITY through the FIFO, READ
/// (10) and WRITE (10) through DBDMA channel 0. A selection that sends its
/// command bytes by DMA raises the chip's DMA request in the channel's
/// status bit 5, which the Mac OS's driver waits for before it starts the
/// channel.
#[test]
fn the_53c94_reads_and_writes_a_disk_through_its_dbdma_channel() {
    let mut bus = TntBus::new(8);
    bus.external.attach_disk(3, image());

    assert_eq!(curio_command(&mut bus, 3, &[0x12, 0, 0, 0, 36, 0]), 0x18);
    let inquiry = curio_pio_in(&mut bus, 36);
    assert_eq!(inquiry[0], 0, "a direct-access device");
    assert_eq!(curio_finish(&mut bus), 0);

    // READ CAPACITY, with its command bytes by DMA: select without ATN.
    bus.ram[0x5000..0x500A].copy_from_slice(&[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    desc(&mut bus, 0x1000, cmd::OUTPUT_LAST << 12, 10, 0x5000);
    desc(&mut bus, 0x1010, cmd::STOP << 12, 0, 0);
    curio_w(&mut bus, 4, 3);
    curio_w(&mut bus, 0, 10);
    curio_w(&mut bus, 1, 0);
    curio_w(&mut bus, 3, 0xC1);
    assert_eq!(curio_r(&mut bus, 4) & 7, 2, "command phase");
    let s = dma_r(&mut bus, CURIO_DMA, dreg::STATUS);
    assert_eq!(s as u8 & CURIO_DREQ, CURIO_DREQ, "DMA request in s5");
    dma_start(&mut bus, CURIO_DMA, 0x1000);
    assert_eq!(
        dma_r(&mut bus, CURIO_DMA, dreg::STATUS) as u8 & CURIO_DREQ,
        0
    );
    curio_r(&mut bus, 5);
    let cap = curio_pio_in(&mut bus, 8);
    assert_eq!(cap, [0, 0, 0, 63, 0, 0, 2, 0]);
    assert_eq!(curio_finish(&mut bus), 0);

    // READ (10): blocks 5 and 6 to RAM by DMA.
    bus.write32(GC_BASE + 0x24, le(1 << irq::CURIO_DMA));
    desc(
        &mut bus,
        0x1000,
        cmd::INPUT_LAST << 12 | INT_ALWAYS,
        1024,
        0x8000,
    );
    desc(&mut bus, 0x1010, cmd::STOP << 12, 0, 0);
    curio_command(&mut bus, 3, &[0x28, 0, 0, 0, 0, 5, 0, 0, 2, 0]);
    dma_start(&mut bus, CURIO_DMA, 0x1000);
    curio_w(&mut bus, 0, 0);
    curio_w(&mut bus, 1, 4);
    curio_w(&mut bus, 3, 0x90);
    assert_eq!(bus.ram[0x8000..0x8400], image()[5 * 512..7 * 512]);
    assert!(line(&bus, irq::CURIO_DMA) && bus.irq_pending());
    assert_ne!(curio_r(&mut bus, 4) & 0x10, 0, "terminal count");
    assert_eq!(curio_r(&mut bus, 4) & 7, 3, "status phase");
    curio_r(&mut bus, 5);
    assert_eq!(curio_finish(&mut bus), 0);
    dma_w(&mut bus, CURIO_DMA, dreg::CONTROL, status::RUN << 16);
    assert!(!line(&bus, irq::CURIO_DMA));

    // WRITE (10): one block to block 9.
    let block: Vec<u8> = (0..512).map(|i| (i * 11) as u8).collect();
    bus.ram[0x9000..0x9200].copy_from_slice(&block);
    desc(&mut bus, 0x1000, cmd::OUTPUT_LAST << 12, 512, 0x9000);
    desc(&mut bus, 0x1010, cmd::STOP << 12, 0, 0);
    curio_command(&mut bus, 3, &[0x2A, 0, 0, 0, 0, 9, 0, 0, 1, 0]);
    assert_eq!(curio_r(&mut bus, 4) & 7, 0, "data out");
    dma_start(&mut bus, CURIO_DMA, 0x1000);
    curio_w(&mut bus, 0, 0);
    curio_w(&mut bus, 1, 2);
    curio_w(&mut bus, 3, 0x90);
    assert_eq!(curio_r(&mut bus, 4) & 7, 3, "status phase");
    curio_r(&mut bus, 5);
    assert_eq!(curio_finish(&mut bus), 0);
    assert_eq!(
        bus.external.disk_at(3).unwrap()[9 * 512..10 * 512],
        block[..]
    );
    assert_eq!(bus.scsi.curio_dma.descriptors, 3, "STOPs not counted");
}

/// A state saved in the middle of a MESH transfer carries the chips, the
/// channels and the disks: the restored machine finishes the read.
#[test]
fn a_state_saved_mid_transfer_finishes_it() {
    let mut m = Pm8500::new(8);
    m.attach_internal_disk(0, image());
    m.attach_external_disk(4, image());
    let bus = &mut m.bus;
    mesh_w(bus, 3, seq::RESET_MESH);
    mesh_w(bus, 10, 0xFF);
    mesh_command(bus, 0, &[0x08, 0, 0, 7, 1, 0]);
    assert_eq!(mesh_phase(bus), 1);
    mesh_w(bus, 0, 0);
    mesh_w(bus, 1, 2);
    mesh_w(bus, 3, seq::DATA_IN);
    let first: Vec<u8> = (0..100).map(|_| mesh_r(bus, 2)).collect();
    curio_w(bus, 8, 0x47);
    let state = m.save_state();

    let mut n = Pm8500::new(8);
    n.load_state(&state).expect("loads");
    let bus = &mut n.bus;
    assert_eq!(curio_r(bus, 8), 0x47, "the 53C94's configuration");
    let rest: Vec<u8> = (0..412).map(|_| mesh_r(bus, 2)).collect();
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    assert_eq!([first, rest].concat(), image()[7 * 512..8 * 512]);
    assert_eq!(mesh_finish(bus), 0);
    assert_eq!(bus.external.disk_at(4).unwrap(), &image()[..]);
}
