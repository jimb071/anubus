//! The Beige G3's SCSI bus through Heathrow's registers: MESH at `+0x10000`
//! and its DBDMA channel at `+0x8000`, with their interrupt lines.

use super::*;
use crate::dbdma::{cmd, reg, status};
use crate::mesh::{seq, EXC_PHASE_MISMATCH, INT_CMD_DONE, INT_EXCEPTION};
use ppc_core::Bus;

const MESH: u32 = HEATHROW_BASE + 0x1_0000;
const MESH_DMA: u32 = HEATHROW_BASE + 0x8000;

/// Interrupt when the descriptor is done.
const INT_ALWAYS: u16 = 3 << 4;

fn mesh_w(bus: &mut G3Bus, r: u32, v: u8) {
    bus.write8(MESH + 16 * r, v);
}

fn mesh_r(bus: &mut G3Bus, r: u32) -> u8 {
    bus.read8(MESH + 16 * r)
}

/// A DBDMA channel register, little-endian as the drivers write it.
fn dma_w(bus: &mut G3Bus, r: u32, v: u32) {
    bus.write32(MESH_DMA + r, v.swap_bytes());
}

fn dma_r(bus: &mut G3Bus, r: u32) -> u32 {
    bus.read32(MESH_DMA + r).swap_bytes()
}

/// Start the channel at the descriptors at `at`.
fn dma_start(bus: &mut G3Bus, at: u32) {
    dma_w(bus, reg::CONTROL, status::RUN << 16);
    dma_w(bus, reg::COMMAND_PTR_LO, at);
    dma_w(bus, reg::CONTROL, status::RUN << 16 | status::RUN);
}

/// A descriptor in RAM (little-endian fields).
fn desc(bus: &mut G3Bus, at: usize, command: u16, req: u16, address: u32) {
    let ram = &mut bus.ram;
    ram[at..at + 2].copy_from_slice(&req.to_le_bytes());
    ram[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
    ram[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
    ram[at + 8..at + 16].fill(0);
}

/// A 64-block disk whose bytes tell their block and offset apart.
fn image() -> Vec<u8> {
    (0..64 * 512).map(|i| (i / 512 * 3 + i % 7) as u8).collect()
}

/// Heathrow's latched interrupt events (lines 0 to 31).
fn events(bus: &mut G3Bus) -> u32 {
    bus.read32(HEATHROW_BASE + 0x20).swap_bytes()
}

/// Wait for MESH's interrupt register, return (interrupt, exception) and
/// acknowledge them.
fn mesh_wait(bus: &mut G3Bus) -> (u8, u8) {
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

/// The bus phase once REQ is back after a phase.
fn mesh_phase(bus: &mut G3Bus) -> u8 {
    mesh_r(bus, 4);
    mesh_r(bus, 4) & 7
}

/// Select `id` without ATN and send `cdb` through the FIFO.
fn mesh_command(bus: &mut G3Bus, id: u8, cdb: &[u8]) {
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

/// The status and message phases, then bus free; the status byte.
fn mesh_finish(bus: &mut G3Bus) -> u8 {
    assert_eq!(mesh_phase(bus), 3, "status");
    mesh_w(bus, 0, 1);
    mesh_w(bus, 1, 0);
    mesh_w(bus, 3, seq::STATUS);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    let st = mesh_r(bus, 2);
    mesh_w(bus, 0, 1);
    mesh_w(bus, 3, seq::MSG_IN);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    assert_eq!(mesh_r(bus, 2), 0, "COMMAND COMPLETE");
    mesh_w(bus, 3, seq::BUS_FREE);
    assert_eq!(mesh_wait(bus), (INT_CMD_DONE, 0));
    st
}

/// A disk on MESH answers INQUIRY through the FIFO, then READ (10) and
/// WRITE (10) move their data through the DBDMA channel: the data lands in
/// RAM (and is noted for the instruction cache), the descriptor's interrupt
/// is Heathrow's line 0 and MESH's own is line 12.
#[test]
fn a_scsi_disk_on_mesh_is_read_and_written_through_the_dbdma_channel() {
    let mut bus = G3Bus::new(8);
    bus.attach_scsi_disk(2, image());
    mesh_w(&mut bus, 3, seq::RESET_MESH);
    mesh_w(&mut bus, 10, 0xFF);
    // The driver's interrupt mask: command done, exception, error; and
    // Heathrow's, for the channel's line.
    mesh_w(&mut bus, 9, 7);
    bus.int_enable[0] = 1 << irq::MESH_DMA;

    // Nobody at ID 0: the selection times out.
    mesh_w(&mut bus, 12, 0);
    mesh_w(&mut bus, 3, seq::ARBITRATE);
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    mesh_w(&mut bus, 3, seq::SELECT);
    assert_eq!(mesh_wait(&mut bus).0, INT_EXCEPTION);
    assert_eq!(bus.mesh.timeouts[0], 1);
    mesh_w(&mut bus, 3, seq::BUS_FREE);
    mesh_wait(&mut bus);

    mesh_command(&mut bus, 2, &[0x12, 0, 0, 0, 36, 0]);
    assert_eq!(mesh_phase(&mut bus), 1, "data in");
    mesh_w(&mut bus, 0, 36);
    mesh_w(&mut bus, 1, 0);
    mesh_w(&mut bus, 3, seq::DATA_IN);
    let mut inquiry = Vec::new();
    while inquiry.len() < 36 {
        assert!(mesh_r(&mut bus, 6) > 0, "bytes in the FIFO");
        inquiry.push(mesh_r(&mut bus, 2));
    }
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    assert_eq!(inquiry[0], 0, "a direct-access device");
    assert_eq!(mesh_finish(&mut bus), 0);
    assert_ne!(events(&mut bus) & 1 << irq::MESH, 0, "MESH's line");
    assert_eq!(events(&mut bus) & 1 << irq::MESH_DMA, 0);

    // READ (10): blocks 2 and 3 into RAM at 0x4000, in two descriptors.
    desc(&mut bus, 0x1000, cmd::INPUT_MORE << 12, 512, 0x4000);
    desc(
        &mut bus,
        0x1010,
        cmd::INPUT_LAST << 12 | INT_ALWAYS,
        512,
        0x4200,
    );
    desc(&mut bus, 0x1020, cmd::STOP << 12, 0, 0);
    mesh_command(&mut bus, 2, &[0x28, 0, 0, 0, 0, 2, 0, 0, 2, 0]);
    assert_eq!(mesh_phase(&mut bus), 1, "data in");
    dma_start(&mut bus, 0x1000);
    assert_eq!(bus.ram[0x4000..0x4004], [0; 4], "nothing before the phase");
    mesh_w(&mut bus, 0, 0);
    mesh_w(&mut bus, 1, 4);
    mesh_w(&mut bus, 3, seq::DATA_IN | seq::DMA);
    assert_eq!(mesh_r(&mut bus, 6), 0, "nothing goes through the FIFO");
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    assert_eq!(bus.ram[0x4000..0x4400], image()[2 * 512..4 * 512]);
    assert!(
        bus.mesh_dma.wrote.contains(&(0x4000, 0x4200)),
        "{:x?}",
        bus.mesh_dma.wrote
    );
    assert!(bus.irq_pending());
    assert_ne!(
        events(&mut bus) & 1 << irq::MESH_DMA,
        0,
        "the channel's line"
    );
    // Residual counts of 0, and the channel on its STOP.
    assert_eq!(bus.ram[0x100C..0x100E], [0, 0]);
    assert_eq!(bus.ram[0x101C..0x101E], [0, 0]);
    assert_eq!(dma_r(&mut bus, reg::COMMAND_PTR_LO), 0x1020);
    assert_eq!(dma_r(&mut bus, reg::STATUS) & 0xFF00, status::RUN);
    assert_eq!(mesh_finish(&mut bus), 0);
    // The channel's interrupt is a pulse: the line is low again later.
    assert_ne!(bus.int_level[0] & 1 << irq::MESH_DMA, 0);
    assert!(bus.timing_busy(), "the pulse is timed finely");
    for _ in 0..100 {
        bus.advance(10_000);
    }
    assert_eq!(bus.int_level[0] & 1 << irq::MESH_DMA, 0);

    // WRITE (10): one block from RAM to block 9.
    dma_w(&mut bus, reg::CONTROL, status::RUN << 16);
    let block: Vec<u8> = (0..512).map(|i| (i * 5) as u8).collect();
    bus.ram[0x6000..0x6200].copy_from_slice(&block);
    desc(&mut bus, 0x1100, cmd::OUTPUT_LAST << 12, 512, 0x6000);
    desc(&mut bus, 0x1110, cmd::STOP << 12, 0, 0);
    mesh_command(&mut bus, 2, &[0x2A, 0, 0, 0, 0, 9, 0, 0, 1, 0]);
    assert_eq!(mesh_phase(&mut bus), 0, "data out");
    // The phase command first this time, then the channel.
    mesh_w(&mut bus, 0, 0);
    mesh_w(&mut bus, 1, 2);
    mesh_w(&mut bus, 3, seq::DATA_OUT | seq::DMA);
    assert_eq!(mesh_r(&mut bus, 10), 0, "waiting for the channel");
    dma_start(&mut bus, 0x1100);
    assert_eq!(mesh_wait(&mut bus), (INT_CMD_DONE, 0));
    assert_eq!(mesh_finish(&mut bus), 0);
    assert_eq!(bus.scsi.disk_at(2).unwrap()[9 * 512..10 * 512], block[..]);
    assert_eq!(bus.mesh.scsi_commands[2], 3);
    assert_eq!((bus.scsi.blocks_read, bus.scsi.blocks_written), (2, 1));

    // A DMA phase the target ends early is a phase mismatch with the
    // residual count: INQUIRY gives 5 bytes of the 16 asked for.
    dma_w(&mut bus, reg::CONTROL, status::RUN << 16);
    desc(&mut bus, 0x1200, cmd::INPUT_LAST << 12, 16, 0x7000);
    desc(&mut bus, 0x1210, cmd::STOP << 12, 0, 0);
    mesh_command(&mut bus, 2, &[0x12, 0, 0, 0, 5, 0]);
    dma_start(&mut bus, 0x1200);
    mesh_w(&mut bus, 0, 16);
    mesh_w(&mut bus, 1, 0);
    mesh_w(&mut bus, 3, seq::DATA_IN | seq::DMA);
    assert_eq!(mesh_wait(&mut bus), (INT_EXCEPTION, EXC_PHASE_MISMATCH));
    assert_eq!(mesh_r(&mut bus, 0), 11, "the residual count");
    assert_eq!(bus.ram[0x7000], 0, "the first INQUIRY byte came");
    assert_eq!(mesh_finish(&mut bus), 0);
}

/// The machine's state keeps a SCSI disk on MESH with what was written to
/// it.
#[test]
fn a_scsi_disk_on_mesh_is_in_the_saved_state() {
    let mut m = BeigeG3::new(8);
    assert!(m.load_rom(&vec![0u8; ROM_SIZE]));
    m.bus.attach_scsi_disk(4, image());
    let state = m.save_state();
    let mut again = BeigeG3::new(8);
    assert!(again.load_rom(&vec![0u8; ROM_SIZE]));
    assert!(!again.bus.scsi.has_target(4));
    again.load_state(&state).expect("loads");
    assert_eq!(again.bus.scsi.disk_at(4), Some(&image()[..]));
}
