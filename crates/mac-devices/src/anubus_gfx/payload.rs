//! Bare-metal PowerPC payloads that drive the card's command ring
//! ([`super::ring`]), and the same drawing through the Radeon 7500's
//! registers, for the machines' tests and benchmarks: code a test puts in
//! guest RAM and runs in real mode from Open Firmware's prompt, with no
//! system. They are what a driver's inner loops look like, written out
//! as instructions.

/// PowerPC instructions.
pub mod ppc {
    pub fn lis(d: u32, imm: u32) -> u32 {
        15 << 26 | d << 21 | (imm & 0xFFFF)
    }
    pub fn ori(a: u32, s: u32, imm: u32) -> u32 {
        24 << 26 | s << 21 | a << 16 | (imm & 0xFFFF)
    }
    pub fn addi(d: u32, a: u32, imm: i32) -> u32 {
        14 << 26 | d << 21 | a << 16 | (imm as u32 & 0xFFFF)
    }
    /// `addic.`: add and set CR0.
    pub fn addic_dot(d: u32, a: u32, imm: i32) -> u32 {
        13 << 26 | d << 21 | a << 16 | (imm as u32 & 0xFFFF)
    }
    pub fn stw(s: u32, d: i32, a: u32) -> u32 {
        36 << 26 | s << 21 | a << 16 | (d as u32 & 0xFFFF)
    }
    /// `stwbrx`: a little-endian store, as PCI registers take them.
    pub fn stwbrx(s: u32, a: u32, b: u32) -> u32 {
        31 << 26 | s << 21 | a << 16 | b << 11 | 662 << 1
    }
    pub fn mtctr(s: u32) -> u32 {
        31 << 26 | s << 21 | 9 << 16 | 467 << 1
    }
    /// `bdnz` to `disp` bytes from here.
    pub fn bdnz(disp: i32) -> u32 {
        16 << 26 | 16 << 21 | (disp as u32 & 0xFFFC)
    }
    /// `bne` (CR0) to `disp` bytes from here.
    pub fn bne(disp: i32) -> u32 {
        16 << 26 | 4 << 21 | 2 << 16 | (disp as u32 & 0xFFFC)
    }
    /// `b .`: where a payload ends.
    pub const STOP: u32 = 18 << 26;
    pub const SYNC: u32 = 0x7C00_04AC;
    /// A 32-bit constant into `d`.
    pub fn li32(d: u32, v: u32) -> [u32; 2] {
        [lis(d, v >> 16), ori(d, d, v & 0xFFFF)]
    }
}

/// Fills through the card's ring: `batches`
/// times, `per` `FILL` commands of `w`x`h` written into the ring (at
/// `ring`, from its start) and one doorbell. `regs` is the card's register
/// window.
pub fn ring_fills(regs: u32, ring: u32, batches: u32, per: u32, (w, h): (u32, u32)) -> Vec<u32> {
    use super::ring::{op, reg};
    use ppc::*;
    let mut c = Vec::new();
    // r20 the batches left; r21 the registers; r22 0 (the head); r23 the
    // tail after a batch; r12 the RING_HEAD offset, r13 RING_TAIL's.
    c.extend(li32(20, batches));
    c.extend(li32(21, regs));
    c.extend(li32(22, 0));
    c.extend(li32(23, per * 24));
    c.extend(li32(12, reg::RING_HEAD));
    c.extend(li32(13, reg::RING_TAIL));
    c.extend(li32(5, u32::from(op::FILL) << 24 | 6));
    c.extend(li32(8, w));
    c.extend(li32(9, h));
    c.extend(li32(10, 0x0000_8000));
    // The ring's place and size (64 KB), as a driver sets it up.
    c.extend(li32(14, reg::RING_BASE));
    c.extend(li32(15, ring));
    c.push(stwbrx(15, 21, 14));
    c.extend(li32(14, reg::RING_SIZE));
    c.extend(li32(15, 1 << 16));
    c.push(stwbrx(15, 21, 14));
    let batch = c.len();
    // The ring emptied; the batch's commands, x and y moving, the colour
    // changing.
    c.push(stwbrx(22, 21, 12));
    c.extend(li32(4, ring));
    c.extend(li32(6, 0));
    c.extend(li32(7, 0));
    c.extend(li32(3, per));
    c.push(mtctr(3));
    let fill = c.len();
    c.push(stw(5, 0, 4));
    c.push(stw(6, 4, 4));
    c.push(stw(7, 8, 4));
    c.push(stw(8, 12, 4));
    c.push(stw(9, 16, 4));
    c.push(stw(10, 20, 4));
    c.push(addi(4, 4, 24));
    c.push(addi(6, 6, 4));
    c.push(addi(7, 7, 3));
    c.push(addi(10, 10, 1));
    c.push(bdnz((fill as i32 - c.len() as i32) * 4));
    // The doorbell.
    c.push(SYNC);
    c.push(stwbrx(23, 21, 13));
    c.push(addic_dot(20, 20, -1));
    c.push(bne((batch as i32 - c.len() as i32) * 4));
    c.push(STOP);
    c
}

/// The same fills through the Radeon 7500's registers, as ATI's drivers
/// draw with it: the brush colour, `DST_Y_X`, then `DST_HEIGHT_WIDTH`, which
/// starts the fill (the control word and the destination set before).
pub fn radeon_fills(regs: u32, count: u32, (w, h): (u32, u32)) -> Vec<u32> {
    use crate::rage128::reg;
    use ppc::*;
    let mut c = Vec::new();
    c.extend(li32(21, regs));
    c.extend(li32(12, reg::DP_BRUSH_FRGD_CLR));
    c.extend(li32(13, reg::DST_Y_X));
    c.extend(li32(14, reg::DST_HEIGHT_WIDTH));
    c.extend(li32(9, h << 16 | w));
    c.extend(li32(10, 0x0000_8000));
    c.extend(li32(7, 0));
    c.extend(li32(3, count));
    c.push(mtctr(3));
    let fill = c.len();
    c.push(stwbrx(10, 21, 12));
    c.push(stwbrx(7, 21, 13));
    c.push(stwbrx(9, 21, 14));
    // y + 3, x + 4 (DST_Y_X is y << 16 | x), the colour changing.
    c.extend(li32(3, 3 << 16 | 4));
    c.push(31 << 26 | 7 << 21 | 7 << 16 | 3 << 11 | 266 << 1);
    c.push(addi(10, 10, 1));
    c.push(bdnz((fill as i32 - c.len() as i32) * 4));
    c.push(SYNC);
    c.push(STOP);
    c
}
