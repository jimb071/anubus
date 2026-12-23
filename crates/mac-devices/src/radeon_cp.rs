//! The Radeon 7500's command processor (CP): its view of memory (the GPU
//! address space), the ring buffer and indirect buffers it fetches over
//! the bus, the write-back of its read pointer and of the scratch
//! registers, the microcode RAM, and the software interrupt the drivers'
//! fences use.
//!
//! **The GPU address space** ([`Rage128::gpu_target`]):
//! - `MC_FB_LOCATION` (`0x148`): video RAM from `(v & 0xFFFF) << 16` to
//!   `(v >> 16) << 16 | 0xFFFF`. Mac OS 9's ATI driver puts it where the
//!   BAR is (`0x9800_0000`); Mac OS X's at 0.
//! - `MC_AGP_LOCATION` (`0x14C`): AGP space, the same layout. An address
//!   there is `AGP_BASE` (`0x170`) plus its offset on the AGP bus, which
//!   the host bridge's GART translates ([`BusMaster::agp`]).
//! - `AIC_CTRL` (`0x1D0`) bit 0: the card's own PCI GART. An address from
//!   `AIC_LO_ADDR` (`0x1DC`) to `AIC_HI_ADDR` (`0x1E0`) is looked up in the
//!   table at `AIC_PT_BASE` (`0x1D8`), one little-endian page address per
//!   4 KB page. Mac OS X 10.2's `ATIRadeon` uses it when the card is not
//!   an AGP device to it.
//! - Any other address goes to the bus as it is (system memory).
//!
//! **The ring.** `CP_RB_BASE` (`0x700`) is its GPU address; `CP_RB_CNTL`
//! (`0x704`) bits 5-0 give its size, `2 << n` dwords, bits 17-16 the byte
//! swapping of what is fetched (2: within 32 bits, as a big-endian host
//! writes it), bit 27 (`RB_NO_UPDATE`) turns the read pointer's
//! write-back off. A write to `CP_RB_WPTR` (`0x714`) runs every complete
//! packet from `CP_RB_RPTR` (`0x710`) up to it; `CP_RB_RPTR` then reads
//! the new position and, unless `RB_NO_UPDATE`, it is written to
//! `CP_RB_RPTR_ADDR` (`0x70C`). The engine is idle again at once.
//!
//! **Indirect buffers.** A write to `CP_IB_BUFSZ` (`0x73C`, by a type-0
//! packet or the processor) runs the buffer at `CP_IB_BASE` (`0x738`), that
//! many dwords, with the ring's byte swapping, before the stream goes on.
//!
//! **Write-back.** A write to `SCRATCH_REG0`-`7` (`0x15E0`-`0x15FC`) whose
//! bit is set in `SCRATCH_UMSK` (`0x770`) is copied to `SCRATCH_ADDR`
//! (`0x774`) plus four times its number. Write-back is little-endian, as
//! Linux's radeon driver reads it on a big-endian host.
//!
//! **Microcode.** `CP_ME_RAM_ADDR` (`0x7D4`) sets the address,
//! `CP_ME_RAM_DATAH` (`0x7DC`) then `CP_ME_RAM_DATAL` (`0x7E0`) store one
//! 64-bit word and advance it; `CP_ME_RAM_RADDR` (`0x7D8`) reads back. The
//! microcode is kept but not run: the packets are interpreted.
//!
//! **The queue** (`CP_CSQ_CNTL`, `0x740`): bits 31-28 the mode (0 off, 1
//! the primary queue by PIO, otherwise ring and indirect buffers
//! bus-mastered). It reads back with the free entries of the primary
//! (bits 7-0, 192) and indirect (bits 15-8, 64) queues while a mode is
//! set, 0 while off. Packets written to the PIO port at `0x1000` run as
//! each completes.
//!
//! **Copies from system memory.** The 2D engine reads video RAM; a copy
//! started by the registers whose source (`SRC_OFFSET`, `0x15AC`) is
//! outside it, in AGP space as Mac OS X 10.2 uploads its windows'
//! pictures, has its rows fetched through the bus master first, with the
//! byte swap `SRC_ENDIAN` (`0x15D4`, bits 1-0) asks
//! (`Rage128::radeon_agp_source`). `SRC_OFFSET`/`SRC_PITCH` (`0x15B0`)
//! and `DST_OFFSET`/`DST_PITCH` (`0x1404`/`0x1408`) are the halves of
//! `SRC_PITCH_OFFSET` and `DST_PITCH_OFFSET`; their byte pitches are kept
//! exact for copies the registers start (the pitch/offset words hold 64-byte
//! units, and Mac OS X uploads textures at pitches of 32-byte multiples).
//!
//! **Software interrupt.** A write to `GEN_INT_STATUS` with bit 26
//! (`SW_INT_FIRE`) sets bit 25 (`SW_INT_TEST`), an interrupt when
//! `GEN_INT_CNTL` bit 25 enables it.

use crate::rage128::{reg, Rage128};

/// The command processor's registers and the others its address space
/// depends on.
pub mod cp {
    pub const MC_FB_LOCATION: u32 = 0x0148;
    pub const MC_AGP_LOCATION: u32 = 0x014C;
    pub const AGP_BASE: u32 = 0x0170;
    pub const AIC_CTRL: u32 = 0x01D0;
    pub const AIC_PT_BASE: u32 = 0x01D8;
    pub const AIC_LO_ADDR: u32 = 0x01DC;
    pub const AIC_HI_ADDR: u32 = 0x01E0;
    pub const CP_RB_BASE: u32 = 0x0700;
    pub const CP_RB_CNTL: u32 = 0x0704;
    pub const CP_RB_RPTR_ADDR: u32 = 0x070C;
    pub const CP_RB_RPTR: u32 = 0x0710;
    pub const CP_RB_WPTR: u32 = 0x0714;
    pub const CP_RB_WPTR_DELAY: u32 = 0x0718;
    pub const CP_IB_BASE: u32 = 0x0738;
    pub const CP_IB_BUFSZ: u32 = 0x073C;
    pub const CP_CSQ_CNTL: u32 = 0x0740;
    pub const SCRATCH_UMSK: u32 = 0x0770;
    pub const SCRATCH_ADDR: u32 = 0x0774;
    pub const CP_STAT: u32 = 0x07C0;
    pub const CP_ME_RAM_ADDR: u32 = 0x07D4;
    pub const CP_ME_RAM_RADDR: u32 = 0x07D8;
    pub const CP_ME_RAM_DATAH: u32 = 0x07DC;
    pub const CP_ME_RAM_DATAL: u32 = 0x07E0;
    pub const CP_CSQ_STAT: u32 = 0x07F8;
    pub const SCRATCH_REG0: u32 = 0x15E0;
    /// `CP_RB_CNTL`: no write-back of the read pointer.
    pub const RB_NO_UPDATE: u32 = 1 << 27;
    /// `GEN_INT_STATUS` / `GEN_INT_CNTL`: the software interrupt.
    pub const SW_INT: u32 = 1 << 25;
    pub const SW_INT_FIRE: u32 = 1 << 26;
    /// The free entries `CP_CSQ_CNTL` reports in an enabled mode (the
    /// sizes of the queues were not checked against a real card).
    pub const CSQ_FREE_PRIMARY: u32 = 0xC0;
    pub const CSQ_FREE_INDIRECT: u32 = 0x40;
}

/// What the card's bus master reaches outside its video RAM.
pub trait BusMaster {
    /// A word of system memory at bus address `addr`, little-endian.
    fn read32(&mut self, addr: u32) -> u32;
    /// Store a word, little-endian.
    fn write32(&mut self, addr: u32, v: u32);
    /// The bus address an AGP address becomes through the host bridge's
    /// GART (the address itself when there is none or it is off).
    fn agp(&mut self, addr: u32) -> u32 {
        addr
    }
}

/// System memory alone, at bus address 0 (tests; a machine without a
/// GART).
pub struct Ram<'a>(pub &'a mut [u8]);

impl BusMaster for Ram<'_> {
    fn read32(&mut self, addr: u32) -> u32 {
        let i = addr as usize;
        self.0
            .get(i..i + 4)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn write32(&mut self, addr: u32, v: u32) {
        let i = addr as usize;
        if let Some(b) = self.0.get_mut(i..i + 4) {
            b.copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// System memory at bus address 0 that the card only reads (a Rage 128's
/// vertex arrays): stores are dropped.
pub struct SystemRam<'a>(pub &'a [u8]);

impl BusMaster for SystemRam<'_> {
    fn read32(&mut self, addr: u32) -> u32 {
        let i = addr as usize;
        self.0
            .get(i..i.saturating_add(4))
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn write32(&mut self, _addr: u32, _v: u32) {}
}

/// Where a GPU address lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Video RAM, at this byte offset.
    Vram(usize),
    /// System memory, at this bus address.
    Bus(u32),
}

/// A kind of draw for [`CpState::draw_kinds`]: the packet's opcode, the
/// vertex format, the control word's low half, the vertex array words,
/// and `PP_CNTL`, the TCL output format and the light model.
pub type DrawKind = (u32, u32, u32, [u32; 9], [u32; 3]);

/// The command processor's working state. None of it is in a save state:
/// the ring and buffers run to completion when the driver hands them
/// over, the queued write-backs are done before the next instruction,
/// and the microcode is not run (a restored card has none until the
/// driver loads it again).
#[derive(Default)]
pub struct CpState {
    /// During a draw: where in the stretch past video RAM each unit's
    /// texture from AGP memory was fetched to
    /// (`Rage128::fetch_agp_textures`).
    pub agp_textures: [Option<usize>; 2],
    /// Draws whose texture was fetched from AGP memory (diagnostics).
    pub agp_texture_draws: u64,
    /// The microcode RAM: 256 words of 64 bits, high then low.
    pub me_ram: Vec<(u32, u32)>,
    pub me_addr: u32,
    /// The ring's write pointer moved: run it at the next service.
    pub kick: bool,
    /// Writes waiting for the bus: (GPU address, value).
    pub writebacks: Vec<(u32, u32)>,
    /// Ring dwords and indirect-buffer dwords executed (diagnostics).
    pub ring_dwords: u64,
    pub ib_dwords: u64,
    /// Ring runs (diagnostics).
    pub ring_runs: u64,
    /// The vertex array `3D_LOAD_VBPNTR` set (a packet's state, not a
    /// register's: lost with a save, which the drivers set again before
    /// each draw from an array).
    pub vertex_array: crate::radeon_3d::VertexArray,
    /// 3D triangles drawn, their pixels, draws refused (a target or
    /// primitive the rasteriser does not draw), and the video RAM rows
    /// 3D drawing has changed since the presentation last took them
    /// ([`Rage128::take_3d_rows`]).
    pub prims_3d: u64,
    pub pixels_3d: u64,
    pub draws_skipped: u64,
    pub rows_3d: Option<(u32, u32)>,
    /// Dwords written through `SE_TCL_VECTOR_DATA_REG` since the index
    /// was set.
    pub tcl_written: u32,
    /// Pixels drawn by 3D per target (video RAM offset, pitch in bytes):
    /// diagnostics.
    pub targets_3d: std::collections::BTreeMap<(usize, usize), u64>,
    /// Draws whose enabled texture the rasteriser could not read, by
    /// (unit, `PP_TXOFFSET`, `PP_TXFORMAT`): diagnostics.
    pub textures_missing: std::collections::BTreeMap<(u32, u32, u32), u64>,
    /// Copies from system memory: destination `DST_PITCH_OFFSET` and
    /// height<<16 | width (diagnostics, the first 4096 different ones).
    pub uploads: std::collections::BTreeSet<(u32, u32)>,
    /// Textures sampled: `PP_TXOFFSET`, `PP_TXFORMAT`, `PP_TEX_SIZE`,
    /// `PP_TEX_PITCH` (diagnostics, the first 4096 different ones).
    pub textures_used: std::collections::BTreeSet<(u32, u32, u32, u32)>,
    /// The last `3D_LOAD_VBPNTR` packet's count and size words (not the
    /// addresses), and the kinds of draw seen: packet opcode, vertex
    /// format, the control word's low half, those words, `PP_CNTL` and the
    /// TCL output format and light model (diagnostics, the first 512).
    /// (Of the count and up to eight size words: sixteen arrays.)
    pub vbpntr_words: [u32; 9],
    pub draw_kinds: std::collections::BTreeMap<DrawKind, u64>,
    /// The lists a 3D draw works in, kept from draw to draw.
    pub draw_buffers: crate::radeon_3d::DrawBuffers,
    /// A draw's triangles in window coordinates, for the host GPU (apart
    /// from `draw_buffers`, which a draw has taken while this is used).
    pub gpu_wins: Vec<crate::anubus_gfx::raster3d::WinTriangle>,
    /// A command packet from the ring, and the dwords of the indirect
    /// buffers being run (one list a level of chaining), kept from packet
    /// to packet.
    pub packet: Vec<u32>,
    pub ib_lists: Vec<Vec<u32>>,
}

/// A location register's range (inclusive).
fn location(v: u32) -> (u32, u32) {
    ((v & 0xFFFF) << 16, (v & 0xFFFF_0000) | 0xFFFF)
}

/// The byte swap `CP_RB_CNTL` bits 17-16 ask of a fetched dword.
pub(crate) fn swap(v: u32, mode: u32) -> u32 {
    match mode {
        1 => (v >> 8) & 0x00FF_00FF | (v << 8) & 0xFF00_FF00,
        2 => v.swap_bytes(),
        3 => v.rotate_left(16),
        _ => v,
    }
}

impl Rage128 {
    /// Where GPU address `a` lands (see the module's notes).
    pub fn gpu_target(&self, a: u32, mem: &mut dyn BusMaster) -> Target {
        let (fb_lo, fb_hi) = location(self.reg(cp::MC_FB_LOCATION));
        if (fb_lo..=fb_hi).contains(&a) {
            return Target::Vram(((a - fb_lo) as usize) % self.vram.len());
        }
        let (agp_lo, agp_hi) = location(self.reg(cp::MC_AGP_LOCATION));
        if agp_lo < agp_hi && (agp_lo..=agp_hi).contains(&a) {
            let bus = self.reg(cp::AGP_BASE).wrapping_add(a - agp_lo);
            return Target::Bus(mem.agp(bus));
        }
        if self.reg(cp::AIC_CTRL) & 1 != 0 {
            let (lo, hi) = (self.reg(cp::AIC_LO_ADDR), self.reg(cp::AIC_HI_ADDR));
            if (lo..=hi).contains(&a) {
                let table = self.reg(cp::AIC_PT_BASE) & !0xFFF;
                let entry = mem.read32(table.wrapping_add(((a - lo) >> 12) * 4));
                return Target::Bus((entry & !0xFFF) | (a & 0xFFF));
            }
        }
        Target::Bus(a)
    }

    /// A word at GPU address `a`, as the chip reads it (little-endian).
    pub fn gpu_read32(&self, a: u32, mem: &mut dyn BusMaster) -> u32 {
        match self.gpu_target(a, mem) {
            Target::Vram(i) => self
                .vram
                .get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            Target::Bus(b) => mem.read32(b),
        }
    }

    /// Store a word at GPU address `a`, little-endian.
    pub fn gpu_write32(&mut self, a: u32, v: u32, mem: &mut dyn BusMaster) {
        match self.gpu_target(a, mem) {
            Target::Vram(i) => {
                self.host_access(i, i + 4, true);
                if let Some(b) = self.vram.get_mut(i..i + 4) {
                    b.copy_from_slice(&v.to_le_bytes());
                }
            }
            Target::Bus(b) => mem.write32(b, v),
        }
    }

    /// A register write the command processor handles; true when done
    /// (nothing more to store).
    pub(crate) fn radeon_cp_write(&mut self, o: u32, v: u32) -> bool {
        match o {
            cp::CP_RB_WPTR => {
                self.store_reg(o, v);
                self.cp.kick = true;
            }
            cp::CP_RB_BASE | cp::CP_RB_CNTL => {
                // A new ring starts empty.
                self.store_reg(o, v);
                self.store_reg(cp::CP_RB_RPTR, 0);
                self.store_reg(cp::CP_RB_WPTR, 0);
            }
            cp::CP_IB_BUFSZ => {
                self.store_reg(o, v);
                self.pending_ib = Some((self.reg(cp::CP_IB_BASE), v & 0x7_FFFF));
                self.cp.kick = true;
            }
            cp::CP_ME_RAM_ADDR => {
                self.cp.me_addr = v & 0xFF;
                self.store_reg(o, v);
            }
            cp::CP_ME_RAM_DATAH => self.store_reg(o, v),
            cp::CP_ME_RAM_DATAL => {
                let i = self.cp.me_addr as usize;
                if self.cp.me_ram.len() < 256 {
                    self.cp.me_ram.resize(256, (0, 0));
                }
                self.cp.me_ram[i] = (self.reg(cp::CP_ME_RAM_DATAH), v);
                self.cp.me_addr = (self.cp.me_addr + 1) & 0xFF;
                self.store_reg(o, v);
            }
            o if (cp::SCRATCH_REG0..cp::SCRATCH_REG0 + 32).contains(&o) => {
                self.store_reg(o, v);
                let n = (o - cp::SCRATCH_REG0) / 4;
                if self.reg(cp::SCRATCH_UMSK) & (1 << n) != 0 {
                    let at = (self.reg(cp::SCRATCH_ADDR) & !3).wrapping_add(4 * n);
                    self.cp.writebacks.push((at, v));
                }
            }
            reg::GEN_INT_STATUS => {
                // Ones acknowledge; SW_INT_FIRE raises the software
                // interrupt.
                let mut s = self.reg(o) & !v;
                if v & cp::SW_INT_FIRE != 0 {
                    s |= cp::SW_INT;
                }
                self.store_reg(o, s);
            }
            _ => return false,
        }
        true
    }

    /// A register read the command processor answers.
    pub(crate) fn radeon_cp_read(&self, o: u32) -> Option<u32> {
        Some(match o {
            cp::CP_ME_RAM_RADDR => self.cp.me_addr,
            cp::CP_ME_RAM_DATAH | cp::CP_ME_RAM_DATAL => {
                let i = (self.reg(cp::CP_ME_RAM_RADDR) & 0xFF) as usize;
                let (h, l) = self.cp.me_ram.get(i).copied().unwrap_or_default();
                if o == cp::CP_ME_RAM_DATAH {
                    h
                } else {
                    l
                }
            }
            // Idle: nothing queued, nothing being fetched.
            cp::CP_STAT => 0,
            cp::CP_CSQ_CNTL => {
                // The mode (bits 31-28) as written, and the free entries of
                // the primary (bits 7-0) and indirect (bits 15-8) queues:
                // all of them, as the queue is emptied as soon as it is
                // filled. ATI's Mac OS 9 driver reads them as each queue's
                // size right after it picks a mode, then waits for that
                // many before each burst.
                let v = self.reg(o) & 0xF000_0000;
                if v == 0 {
                    v
                } else {
                    v | cp::CSQ_FREE_INDIRECT << 8 | cp::CSQ_FREE_PRIMARY
                }
            }
            cp::CP_CSQ_STAT => {
                // The queue's read and write pointers (both the ring's).
                let r = self.reg(cp::CP_RB_RPTR) & 0x3FF;
                r | r << 10
            }
            _ => return None,
        })
    }

    /// Do what the command processor has waiting: queued write-backs, the
    /// ring up to its write pointer, indirect buffers. Called by the
    /// machine after the processor writes a register, with its memory.
    pub fn radeon_service(&mut self, mem: &mut dyn BusMaster) {
        if !self.is_radeon() {
            return;
        }
        // (A packet can queue more work: a bound keeps a bad stream from
        // spinning.)
        for _ in 0..64 {
            self.flush_writebacks(mem);
            if let Some((base, size)) = self.pending_ib.take() {
                self.run_indirect(base, size, mem);
                continue;
            }
            if !std::mem::take(&mut self.cp.kick) {
                break;
            }
            self.run_ring(mem);
        }
        self.flush_writebacks(mem);
    }

    fn flush_writebacks(&mut self, mem: &mut dyn BusMaster) {
        for (a, v) in std::mem::take(&mut self.cp.writebacks) {
            self.gpu_write32(a, v, mem);
        }
    }

    /// The ring's size in dwords.
    pub fn ring_dwords(&self) -> u32 {
        2 << (self.reg(cp::CP_RB_CNTL) & 0x3F).min(22)
    }

    /// Run the ring from its read pointer to its write pointer.
    fn run_ring(&mut self, mem: &mut dyn BusMaster) {
        let cntl = self.reg(cp::CP_RB_CNTL);
        let size = self.ring_dwords();
        let base = self.reg(cp::CP_RB_BASE) & !3;
        let wptr = self.reg(cp::CP_RB_WPTR) & (size - 1);
        let mut rptr = self.reg(cp::CP_RB_RPTR) & (size - 1);
        let sw = (cntl >> 16) & 3;
        self.cp.ring_runs += 1;
        let fetch = |me: &Self, mem: &mut dyn BusMaster, i: u32| {
            swap(
                me.gpu_read32(base.wrapping_add(4 * (i & (size - 1))), mem),
                sw,
            )
        };
        while rptr != wptr {
            let avail = (wptr.wrapping_sub(rptr)) & (size - 1);
            let h = fetch(self, mem, rptr);
            let need = packet_len(h);
            if need > avail {
                // Not all there yet: wait for the rest.
                break;
            }
            let mut p = std::mem::take(&mut self.cp.packet);
            p.clear();
            p.extend((0..need).map(|k| fetch(self, mem, rptr + k)));
            rptr = (rptr + need) & (size - 1);
            self.cp.ring_dwords += u64::from(need);
            self.cp_packet(&p, mem);
            self.cp.packet = p;
            if let Some((b, s)) = self.pending_ib.take() {
                self.run_indirect(b, s, mem);
            }
        }
        self.store_reg(cp::CP_RB_RPTR, rptr);
        if cntl & cp::RB_NO_UPDATE == 0 {
            let at = self.reg(cp::CP_RB_RPTR_ADDR) & !3;
            self.gpu_write32(at, rptr, mem);
        }
    }

    /// Run `size` dwords at GPU address `base`.
    fn run_indirect(&mut self, base: u32, size: u32, mem: &mut dyn BusMaster) {
        let sw = (self.reg(cp::CP_RB_CNTL) >> 16) & 3;
        // A list from those kept (a buffer chained from this one takes
        // another while this one is in use).
        let mut words = self.cp.ib_lists.pop().unwrap_or_default();
        words.clear();
        words.extend((0..size).map(|k| swap(self.gpu_read32(base.wrapping_add(4 * k), mem), sw)));
        self.cp.ib_dwords += u64::from(size);
        self.indirect_buffers += 1;
        let mut at = 0;
        while at < words.len() {
            let need = packet_len(words[at]) as usize;
            if at + need > words.len() {
                break;
            }
            let p = &words[at..at + need];
            at += need;
            self.cp_packet(p, mem);
            if let Some((b, s)) = self.pending_ib.take() {
                // (Buffers chained from a buffer.)
                self.run_indirect(b, s, mem);
            }
        }
        self.cp.ib_lists.push(words);
    }

    /// The rows of video RAM (in units of the 3D target's pitch) 3D
    /// drawing has changed since the last call: the presentation hook a
    /// front end uses to redraw only what changed.
    pub fn take_3d_rows(&mut self) -> Option<(u32, u32)> {
        self.cp.rows_3d.take()
    }

    /// One packet from the ring or a buffer: the packets the Rage 128 runs,
    /// and the write-backs that come of them.
    fn cp_packet(&mut self, p: &[u32], mem: &mut dyn BusMaster) {
        self.radeon_packet(p, mem);
        self.flush_writebacks(mem);
    }
}

/// A packet's length in dwords, header included, from its header.
pub fn packet_len(h: u32) -> u32 {
    let count = ((h >> 16) & 0x3FFF) + 1;
    match h >> 30 {
        0 | 3 => 1 + count,
        1 => 3,
        _ => 1,
    }
}

/// The byte swap of 2D source data fetched from system memory (bits 1-0,
/// as `CP_RB_CNTL` bits 17-16).
pub const SRC_ENDIAN: u32 = 0x15D4;

impl Rage128 {
    /// Before a write to `DST_HEIGHT_WIDTH` or `DST_WIDTH_HEIGHT` (`trigger`,
    /// value `v`) that copies from a source outside video RAM: Mac OS X
    /// 10.2 uploads its windows' pictures as textures this way, a copy
    /// from AGP memory (`SRC_OFFSET` in the AGP aperture) into video RAM.
    /// Mac OS X writes `SRC_ENDIAN` (`0x15D4`) = 2 before each: system
    /// memory's dwords swapped as `CP_RB_CNTL`'s swap field does (its
    /// pictures are big-endian ARGB; seen, not documented).
    /// The rows the copy reads are fetched through the bus master into a
    /// stretch past the end of video RAM and `SRC_PITCH_OFFSET` pointed
    /// at it; the caller puts both back after the write: Some((the
    /// register's value, video RAM's length)).
    pub(crate) fn radeon_agp_source(
        &mut self,
        trigger: u32,
        v: u32,
        mem: &mut dyn BusMaster,
    ) -> Option<(u32, usize)> {
        let gmc = self.reg(reg::DP_GUI_MASTER_CNTL);
        let rop = (gmc >> 16) & 0xFF;
        if gmc & 1 == 0 || (rop >> 2) & 0x33 == rop & 0x33 || (gmc >> 24) & 7 == 3 {
            return None;
        }
        let src_po = self.reg(reg::SRC_PITCH_OFFSET);
        let gpu = (src_po & 0x3F_FFFF) << 10;
        if matches!(self.gpu_target(gpu, mem), Target::Vram(_)) {
            return None;
        }
        let pitch = self.reg(reg::SRC_PITCH) & 0x3FFF;
        // The source's first row and the rows copied.
        let (y, h) = if trigger == reg::DST_HEIGHT_WIDTH {
            (self.reg(reg::SRC_Y_X) >> 16, v >> 16)
        } else {
            (self.reg(reg::SRC_X_Y) & 0xFFFF, v & 0xFFFF)
        };
        let (y, h) = (y & 0x3FFF, h & 0x3FFF);
        // `SRC_OFFSET`'s part below the dword's 1 KB units (the copy adds
        // it: `Defaults::offset_low`), so the fetch reaches that far too.
        let low = self.reg(reg::SRC_OFFSET) & 0x3FF;
        let bytes = ((y + h) * pitch + low + 3) as usize & !3;
        if pitch == 0 || h == 0 || bytes > 32 << 20 {
            return None;
        }
        // Past video RAM, 1 KB aligned (it already is: its size is a
        // power of two), at a GPU address the offset field can hold.
        let len = self.vram.len();
        let fb = (self.reg(cp::MC_FB_LOCATION) & 0xFFFF) << 16;
        let at = fb.wrapping_add(len as u32);
        self.vram.resize(len + bytes, 0);
        let first = (y * pitch + low) as usize & !3;
        let endian = self.reg(SRC_ENDIAN) & 3;
        for i in (first..bytes).step_by(4) {
            let a = gpu.wrapping_add(i as u32);
            let w = match self.gpu_target(a, mem) {
                Target::Vram(o) => {
                    // (Video RAM as the GPU left it.)
                    self.host_access(o, o + 4, false);
                    let b = &self.vram[o..o + 4];
                    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
                }
                Target::Bus(b) => swap(mem.read32(b), endian),
            };
            self.vram[len + i..len + i + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.store_reg(
            reg::SRC_PITCH_OFFSET,
            src_po & !0x3F_FFFF | (at >> 10) & 0x3F_FFFF,
        );
        if self.cp.uploads.len() < 4096 {
            let hw = if trigger == reg::DST_HEIGHT_WIDTH {
                v
            } else {
                v.rotate_left(16)
            };
            self.cp
                .uploads
                .insert((self.reg(reg::DST_PITCH_OFFSET), hw));
        }
        Some((src_po, len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type0(reg: u32, data: &[u32]) -> Vec<u32> {
        let mut v = vec![((data.len() as u32 - 1) << 16) | (reg >> 2)];
        v.extend_from_slice(data);
        v
    }

    fn put(ram: &mut [u8], at: u32, words: &[u32], big_endian: bool) {
        for (k, w) in words.iter().enumerate() {
            let i = at as usize + 4 * k;
            let b = if big_endian {
                w.to_be_bytes()
            } else {
                w.to_le_bytes()
            };
            ram[i..i + 4].copy_from_slice(&b);
        }
    }

    fn le(ram: &[u8], at: u32) -> u32 {
        let i = at as usize;
        u32::from_le_bytes([ram[i], ram[i + 1], ram[i + 2], ram[i + 3]])
    }

    /// Packets from the ring and from an indirect buffer, run again and
    /// again: they are read into the same lists each time (no
    /// reallocation once they have grown), and do the same.
    #[test]
    fn ring_and_indirect_packets_reuse_their_lists() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 20];
        r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
        r.write(cp::CP_RB_BASE, 0x1_0000, !0);
        r.write(cp::CP_RB_CNTL, 5 | 2 << 16 | cp::RB_NO_UPDATE, !0);
        // An indirect buffer of two scratch writes at 0x4_0000.
        let mut ib = type0(cp::SCRATCH_REG0, &[0x11, 0x22]);
        ib.extend(type0(cp::SCRATCH_REG0 + 8, &[0x33]));
        put(&mut ram, 0x4_0000, &ib, true);
        let mut wptr = 0;
        let mut kept = None;
        for n in 0..10u32 {
            let mut stream = type0(cp::SCRATCH_REG0 + 12, &[n]);
            stream.extend(type0(cp::CP_IB_BASE, &[0x4_0000]));
            stream.extend(type0(cp::CP_IB_BUFSZ, &[ib.len() as u32]));
            for (k, w) in stream.iter().enumerate() {
                put(
                    &mut ram,
                    0x1_0000 + 4 * ((wptr + k as u32) & 63),
                    &[*w],
                    true,
                );
            }
            wptr = (wptr + stream.len() as u32) & 63;
            r.write(cp::CP_RB_WPTR, wptr, !0);
            r.radeon_service(&mut Ram(&mut ram));
            assert_eq!(r.read(cp::CP_RB_RPTR), wptr);
            assert_eq!(r.reg(cp::SCRATCH_REG0 + 12), n);
            assert_eq!(r.reg(cp::SCRATCH_REG0 + 4), 0x22, "the indirect buffer ran");
            let lists = (
                r.cp.packet.as_ptr() as usize,
                r.cp.packet.capacity(),
                r.cp.ib_lists.len(),
                r.cp.ib_lists
                    .first()
                    .map(|l| (l.as_ptr() as usize, l.capacity())),
            );
            if n > 0 {
                assert_eq!(Some(lists), kept, "pass {n} reallocated");
            }
            kept = Some(lists);
            r.write(cp::SCRATCH_REG0 + 4, 0, !0);
        }
        assert_eq!(kept.map(|k| k.2), Some(1), "one list for one level");
    }

    /// The ring in system memory (outside video RAM and AGP space: the
    /// bus as it is), written big-endian with 32-bit swapping on: type-0
    /// writes to a scratch register reach memory through `SCRATCH_ADDR`,
    /// the read pointer is written back, and a packet cut short by the
    /// write pointer waits for the rest.
    #[test]
    fn the_ring_runs_to_the_write_pointer_and_writes_back() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 20];
        r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
        r.write(cp::CP_RB_BASE, 0x1_0000, !0);
        // 2 << 5 = 64 dwords, swapping within 32 bits.
        r.write(cp::CP_RB_CNTL, 5 | 2 << 16, !0);
        r.write(cp::CP_RB_RPTR_ADDR, 0x2_0000, !0);
        r.write(cp::SCRATCH_ADDR, 0x3_0000, !0);
        r.write(cp::SCRATCH_UMSK, 0b101, !0);
        let mut stream = type0(cp::SCRATCH_REG0, &[0x1234]);
        stream.extend(type0(cp::SCRATCH_REG0 + 4, &[0x5555]));
        stream.extend(type0(cp::SCRATCH_REG0 + 8, &[0xBEEF]));
        stream.push(2 << 30); // a type-2 filler
        put(&mut ram, 0x1_0000, &stream, true);
        r.write(cp::CP_RB_WPTR, stream.len() as u32, !0);
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(r.read(cp::CP_RB_RPTR), 7);
        assert_eq!(le(&ram, 0x2_0000), 7, "the read pointer written back");
        assert_eq!(le(&ram, 0x3_0000), 0x1234, "scratch 0");
        assert_eq!(le(&ram, 0x3_0004), 0, "scratch 1 is masked");
        assert_eq!(le(&ram, 0x3_0008), 0xBEEF, "scratch 2");
        assert_eq!(r.reg(cp::SCRATCH_REG0 + 4), 0x5555);
        // Half a packet: the read pointer stays before it.
        let more = type0(cp::SCRATCH_REG0, &[0x77, 0x88]);
        put(&mut ram, 0x1_0000 + 4 * 7, &more, true);
        r.write(cp::CP_RB_WPTR, 7 + 2, !0);
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(r.read(cp::CP_RB_RPTR), 7);
        r.write(cp::CP_RB_WPTR, 7 + 3, !0);
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(r.read(cp::CP_RB_RPTR), 10);
        assert_eq!(le(&ram, 0x3_0000), 0x77);
        assert_eq!(r.reg(cp::SCRATCH_REG0 + 4), 0x88);
        // RB_NO_UPDATE: no write-back of the pointer.
        ram[0x2_0000..0x2_0004].fill(0);
        r.write(cp::CP_RB_CNTL, 5 | 2 << 16 | cp::RB_NO_UPDATE, !0);
        put(&mut ram, 0x1_0000, &[2 << 30], true);
        r.write(cp::CP_RB_WPTR, 1, !0);
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(r.read(cp::CP_RB_RPTR), 1);
        assert_eq!(le(&ram, 0x2_0000), 0);
    }

    /// The ring wraps at its end; an indirect buffer started from the ring
    /// (a type-0 write of `CP_IB_BASE` and `CP_IB_BUFSZ`) runs before the
    /// ring goes on; the software interrupt fires.
    #[test]
    fn the_ring_wraps_and_runs_indirect_buffers() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 20];
        r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
        r.write(cp::CP_RB_BASE, 0x1_0000, !0);
        r.write(cp::CP_RB_CNTL, 2, !0); // 8 dwords, no swap
        r.write(cp::SCRATCH_ADDR, 0x3_0000, !0);
        r.write(cp::SCRATCH_UMSK, 0xFF, !0);
        r.write(reg::GEN_INT_CNTL, cp::SW_INT, !0);
        // The buffer: scratch 3 = 0xCAFE, then fire the interrupt.
        let mut ib = type0(cp::SCRATCH_REG0 + 12, &[0xCAFE]);
        ib.extend(type0(reg::GEN_INT_STATUS, &[cp::SW_INT_FIRE]));
        put(&mut ram, 0x4_0000, &ib, false);
        // Start the ring at 6 so that the packet wraps.
        r.write(cp::CP_RB_WPTR, 6, !0);
        r.store_reg(cp::CP_RB_RPTR, 6);
        let start = type0(cp::CP_IB_BASE, &[0x4_0000, ib.len() as u32]);
        for (k, w) in start.iter().enumerate() {
            put(&mut ram, 0x1_0000 + 4 * ((6 + k as u32) % 8), &[*w], false);
        }
        let after = type0(cp::SCRATCH_REG0 + 16, &[0xD00D]);
        for (k, w) in after.iter().enumerate() {
            put(&mut ram, 0x1_0000 + 4 * ((9 + k as u32) % 8), &[*w], false);
        }
        r.write(cp::CP_RB_WPTR, (6 + 5) % 8, !0);
        assert!(!r.irq());
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(r.read(cp::CP_RB_RPTR), 3);
        assert_eq!(le(&ram, 0x3_000C), 0xCAFE, "from the buffer");
        assert_eq!(le(&ram, 0x3_0010), 0xD00D, "after it");
        assert!(r.irq(), "the software interrupt");
        r.write(reg::GEN_INT_STATUS, cp::SW_INT, !0);
        assert!(!r.irq(), "acknowledged");
    }

    /// The GPU address space: video RAM where `MC_FB_LOCATION` puts it, the
    /// PCI GART's range through its table (Mac OS X's layout), AGP space
    /// through `AGP_BASE` and the host's GART, the rest the bus itself.
    #[test]
    fn gpu_addresses_reach_video_ram_the_gart_agp_and_the_bus() {
        struct Agp<'a>(Ram<'a>);
        impl BusMaster for Agp<'_> {
            fn read32(&mut self, a: u32) -> u32 {
                self.0.read32(a)
            }
            fn write32(&mut self, a: u32, v: u32) {
                self.0.write32(a, v)
            }
            fn agp(&mut self, a: u32) -> u32 {
                a + 0x8_0000
            }
        }
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 20];
        r.write(cp::MC_FB_LOCATION, 0x03FF_0000, !0);
        r.write(cp::MC_AGP_LOCATION, 0xFFFF_0600, !0);
        r.write(cp::AGP_BASE, 0x1000, !0);
        r.write(cp::AIC_PT_BASE, 0x5000, !0);
        r.write(cp::AIC_LO_ADDR, 0x0400_0000, !0);
        r.write(cp::AIC_HI_ADDR, 0x05FF_FFFF, !0);
        put(&mut ram, 0x5000, &[0x7_0000, 0x6_3000], false);
        let mut m = Agp(Ram(&mut ram));
        assert_eq!(r.gpu_target(0x0010_0000, &mut m), Target::Vram(0x10_0000));
        assert_eq!(
            r.gpu_target(0x0400_0010, &mut m),
            Target::Bus(0x0400_0010),
            "GART off"
        );
        r.write(cp::AIC_CTRL, 1, !0);
        assert_eq!(r.gpu_target(0x0400_0010, &mut m), Target::Bus(0x7_0010));
        assert_eq!(r.gpu_target(0x0400_1FFC, &mut m), Target::Bus(0x6_3FFC));
        assert_eq!(
            r.gpu_target(0x0600_0020, &mut m),
            Target::Bus(0x8_1020),
            "AGP"
        );
        // Mac OS 9's layout: video RAM at the BAR's address, AGP space
        // above it, its scratch area in system memory below both.
        r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
        r.write(cp::MC_AGP_LOCATION, 0xFFFF_A000, !0);
        r.write(cp::AIC_CTRL, 0, !0);
        assert_eq!(r.gpu_target(0x0068_2000, &mut m), Target::Bus(0x68_2000));
        assert_eq!(
            r.gpu_target(0xA000_0000, &mut m),
            Target::Bus(0x8_1000),
            "AGP"
        );
        assert_eq!(r.gpu_target(0x9800_0040, &mut m), Target::Vram(0x40));
        r.gpu_write32(0x9800_0040, 0xAABB_CCDD, &mut m);
        assert_eq!(r.vram[0x40..0x44], [0xDD, 0xCC, 0xBB, 0xAA]);
        assert_eq!(r.gpu_read32(0x9800_0040, &mut m), 0xAABB_CCDD);
    }

    /// Mac OS X's texture uploads: `SRC_OFFSET`/`SRC_PITCH` and
    /// `DST_OFFSET`/`DST_PITCH` set the halves of the pitch/offset
    /// registers, and a copy started by `DST_HEIGHT_WIDTH` from an address
    /// in AGP space reads system memory through the bus master; video RAM
    /// and `SRC_PITCH_OFFSET` are as they were afterwards.
    #[test]
    fn a_register_copy_reads_its_source_from_agp_memory() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 16];
        // Source row 1 (pitch 64 bytes) at AGP address 0x0400_1000, which
        // is bus address 0x1000.
        put(&mut ram, 0x1040, &[0x11, 0x22], false);
        put(&mut ram, 0x1080, &[0x33, 0x44], false);
        let len = r.vram.len();
        let mut m = Ram(&mut ram);
        for (reg, v) in [
            (cp::MC_FB_LOCATION, 0x03FF_0000),
            (cp::MC_AGP_LOCATION, 0x05FF_0400),
            (reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF),
            (reg::DP_GUI_MASTER_CNTL, 0x42CC_36F3),
            (reg::SRC_OFFSET, 0x0400_1000),
            (reg::SRC_PITCH, 64),
            (reg::DST_OFFSET, 0x2000),
            // (Not a multiple of 64: the pitch register keeps it exact.)
            (reg::DST_PITCH, 96),
            (reg::SRC_Y_X, 1 << 16),
            (reg::DST_Y_X, 3 << 16 | 4),
            (reg::DST_HEIGHT_WIDTH, 2 << 16 | 2),
        ] {
            r.radeon_packet(&[reg >> 2, v], &mut m);
        }
        assert_eq!(r.reg(reg::SRC_PITCH_OFFSET), 1 << 22 | 0x0400_1000 >> 10);
        assert_eq!(r.reg(reg::DST_PITCH_OFFSET), 1 << 22 | 0x2000 >> 10);
        let px = |r: &Rage128, x: usize, y: usize| {
            let i = 0x2000 + y * 96 + x * 4;
            u32::from_le_bytes([r.vram[i], r.vram[i + 1], r.vram[i + 2], r.vram[i + 3]])
        };
        assert_eq!(px(&r, 4, 3), 0x11);
        assert_eq!(px(&r, 5, 3), 0x22);
        assert_eq!(px(&r, 4, 4), 0x33);
        assert_eq!(px(&r, 5, 4), 0x44);
        assert_eq!(r.vram.len(), len);
    }

    /// `SRC_OFFSET` and `DST_OFFSET` are byte addresses, finer than the
    /// 1 KB units of the pitch/offset registers: Mac OS X 10.2 uploads a
    /// window shadow's tiles from one picture with the source 256 bytes
    /// further each time, and the copy starts there (it once started at
    /// the 1 KB boundary below, so every tile had the first one's
    /// pixels). A later write to `SRC_PITCH_OFFSET` sets `SRC_OFFSET`.
    #[test]
    fn register_copies_start_at_the_byte_offsets() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 16];
        // The picture at AGP 0x0400_1000 (bus 0x1000), pitch 512 bytes;
        // the copy's source is 256 bytes into it.
        put(&mut ram, 0x1000, &[0xAA], false);
        put(&mut ram, 0x1100, &[0x11, 0x22], false);
        put(&mut ram, 0x1300, &[0x33, 0x44], false);
        let mut m = Ram(&mut ram);
        for (reg, v) in [
            (cp::MC_FB_LOCATION, 0x03FF_0000),
            (cp::MC_AGP_LOCATION, 0x05FF_0400),
            (reg::DEFAULT_SC_BOTTOM_RIGHT, 0x1FFF_1FFF),
            (reg::DP_GUI_MASTER_CNTL, 0x42CC_36F3),
            (reg::SRC_OFFSET, 0x0400_1100),
            (reg::SRC_PITCH, 512),
            (reg::DST_OFFSET, 0x2040),
            (reg::DST_PITCH, 64),
            (reg::SRC_Y_X, 0),
            (reg::DST_Y_X, 0),
            (reg::DST_HEIGHT_WIDTH, 2 << 16 | 2),
        ] {
            r.radeon_packet(&[reg >> 2, v], &mut m);
        }
        let px = |r: &Rage128, at: usize| {
            u32::from_le_bytes([r.vram[at], r.vram[at + 1], r.vram[at + 2], r.vram[at + 3]])
        };
        assert_eq!(px(&r, 0x2040), 0x11);
        assert_eq!(px(&r, 0x2044), 0x22);
        assert_eq!(px(&r, 0x2080), 0x33);
        assert_eq!(px(&r, 0x2084), 0x44);
        assert_eq!(px(&r, 0x2000), 0, "nothing before the destination");
        r.radeon_packet(
            &[reg::SRC_PITCH_OFFSET >> 2, 2 << 22 | 0x0400_1000 >> 10],
            &mut m,
        );
        assert_eq!(r.reg(reg::SRC_OFFSET), 0x0400_1000);
        assert_eq!(r.reg(reg::SRC_PITCH), 128);
    }

    /// `CP_CSQ_CNTL` reads its mode back with the queues' free entries,
    /// none while both queues are off; packets written to the PIO port
    /// run at once, and a scratch register they write is written back.
    #[test]
    fn the_queue_reports_free_entries_and_runs_pio_packets() {
        let mut r = Rage128::radeon7500();
        let mut ram = vec![0u8; 1 << 20];
        r.write(cp::CP_CSQ_CNTL, 0, !0);
        assert_eq!(r.read(cp::CP_CSQ_CNTL), 0);
        r.write(cp::CP_CSQ_CNTL, 1 << 28, !0);
        let v = r.read(cp::CP_CSQ_CNTL);
        assert_eq!(v >> 28, 1);
        assert_eq!(v & 0xFF, cp::CSQ_FREE_PRIMARY);
        r.write(cp::MC_FB_LOCATION, 0x9BFF_9800, !0);
        r.write(cp::SCRATCH_ADDR, 0x3_0000, !0);
        r.write(cp::SCRATCH_UMSK, 3, !0);
        for (k, w) in type0(cp::SCRATCH_REG0, &[0x11, 0x22]).iter().enumerate() {
            r.write(0x1000 + 4 * k as u32, *w, !0);
        }
        r.radeon_service(&mut Ram(&mut ram));
        assert_eq!(le(&ram, 0x3_0000), 0x11);
        assert_eq!(le(&ram, 0x3_0004), 0x22);
    }

    /// The microcode RAM takes 64-bit words through its two data ports and
    /// reads them back.
    #[test]
    fn microcode_goes_in_and_reads_back() {
        let mut r = Rage128::radeon7500();
        r.write(cp::CP_ME_RAM_ADDR, 0, !0);
        for k in 0..4 {
            r.write(cp::CP_ME_RAM_DATAH, k, !0);
            r.write(cp::CP_ME_RAM_DATAL, 0x100 + k, !0);
        }
        r.write(cp::CP_ME_RAM_RADDR, 2, !0);
        assert_eq!(r.read(cp::CP_ME_RAM_DATAH), 2);
        assert_eq!(r.read(cp::CP_ME_RAM_DATAL), 0x102);
        assert_eq!(r.read(cp::CP_ME_RAM_ADDR) & 0xFF, 0);
    }
}
