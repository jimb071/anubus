//! Apple's descriptor-based DMA (DBDMA): one channel of the Heathrow Mac I/O
//! chip.
//!
//! A channel walks a list of 16-byte command descriptors in memory and moves
//! data between memory and its device. All register and descriptor fields
//! are little-endian (the PowerPC reads them with byte-reversed loads).
//!
//! Registers (offsets within the channel's 256 bytes):
//! `0x00` ChannelControl (write: mask in the high word, values in the low),
//! `0x04` ChannelStatus, `0x08` CommandPtrHi, `0x0C` CommandPtrLo,
//! `0x10` InterruptSelect, `0x14` BranchSelect, `0x18` WaitSelect,
//! `0x1C` TransferModes, `0x20` Data2PtrHi, `0x24` Data2PtrLo,
//! `0x2C` AddressHi, `0x30` BranchAddressHi.
//!
//! A descriptor: `reqCount` (word), `command` (word: the command in bits
//! 15-12, key in 10-8, and the interrupt, branch and wait conditions in bits
//! 5-4, 3-2 and 1-0), `address` (long), `cmdDep` (long: the branch address,
//! or the data of a quad command), `resCount` (word) and `xferStatus`
//! (word); the last two are written back when the command completes.

/// ChannelStatus bits (the low byte is the device's own status).
pub mod status {
    pub const RUN: u32 = 0x8000;
    pub const PAUSE: u32 = 0x4000;
    pub const FLUSH: u32 = 0x2000;
    pub const WAKE: u32 = 0x1000;
    pub const DEAD: u32 = 0x0800;
    pub const ACTIVE: u32 = 0x0400;
    pub const BT: u32 = 0x0100;
}

/// Descriptor commands.
pub mod cmd {
    pub const OUTPUT_MORE: u16 = 0;
    pub const OUTPUT_LAST: u16 = 1;
    pub const INPUT_MORE: u16 = 2;
    pub const INPUT_LAST: u16 = 3;
    pub const STORE_QUAD: u16 = 4;
    pub const LOAD_QUAD: u16 = 5;
    pub const NOP: u16 = 6;
    pub const STOP: u16 = 7;
}

/// Register offsets.
pub mod reg {
    pub const CONTROL: u32 = 0x00;
    pub const STATUS: u32 = 0x04;
    pub const COMMAND_PTR_HI: u32 = 0x08;
    pub const COMMAND_PTR_LO: u32 = 0x0C;
    pub const INTERRUPT_SELECT: u32 = 0x10;
    pub const BRANCH_SELECT: u32 = 0x14;
    pub const WAIT_SELECT: u32 = 0x18;
    pub const TRANSFER_MODES: u32 = 0x1C;
    pub const DATA2_PTR_HI: u32 = 0x20;
    pub const DATA2_PTR_LO: u32 = 0x24;
    pub const ADDRESS_HI: u32 = 0x2C;
    pub const BRANCH_ADDRESS_HI: u32 = 0x30;
}

/// The device end of a channel.
pub trait DmaDevice {
    /// Device to memory: fill as much of `buf` as there is data for and
    /// return the count; 0 = nothing to give at the moment.
    fn dma_read(&mut self, buf: &mut [u8]) -> usize;
    /// Memory to device: take as much of `buf` as the device wants and
    /// return the count; 0 = it wants nothing at the moment.
    fn dma_write(&mut self, buf: &[u8]) -> usize;
    /// The device's transfer is over (it gave or took everything): an
    /// unfinished descriptor completes with a residual count.
    fn dma_done(&self) -> bool;
    /// The channel was started (RUN went from 0 to 1): a transfer that ended
    /// before is no reason to end the new program's descriptors early.
    fn dma_start(&mut self) {}
    /// A transfer descriptor that ends a program's data (OUTPUT_LAST or
    /// INPUT_LAST) moved its whole count: the terminal count a PC-style
    /// controller ends its command at.
    fn dma_terminal_count(&mut self) {}
    /// A transfer descriptor (INPUT/OUTPUT) completed, whatever its count:
    /// a device that ends descriptors early (one received frame each)
    /// starts afresh with the next.
    fn dma_descriptor_done(&mut self) {}
    /// The low byte of ChannelStatus (device-defined status bits).
    fn dma_status(&self) -> u8 {
        0
    }
    /// A LOAD_QUAD from an address that is not RAM: a device register of
    /// `len` bytes (its little-endian value), if the device has one there.
    fn quad_read(&mut self, _address: u32, _len: usize) -> Option<u32> {
        None
    }
    /// A STORE_QUAD to an address that is not RAM; false if nothing is
    /// there.
    fn quad_write(&mut self, _address: u32, _len: usize, _value: u32) -> bool {
        false
    }
}

/// One DBDMA channel.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Channel {
    status: u32,
    pub command_ptr: u32,
    pub interrupt_select: u32,
    pub branch_select: u32,
    pub wait_select: u32,
    /// The registers that only latch (transfer modes, data 2 pointer, high
    /// address words), by offset / 4.
    latched: [u32; 16],
    /// Bytes of the current INPUT/OUTPUT descriptor already moved.
    done: u32,
    /// A descriptor raised the channel's interrupt (taken by the machine).
    pub irq: bool,
    /// Descriptors completed (diagnostics).
    pub descriptors: u64,
    /// When `Some`, what happened, for diagnostics: a completed descriptor
    /// as `[its address, count << 16 | command, address field, cmdDep]`, a
    /// ChannelControl write as `[0xFFFF_FFFF, value, command pointer, 0]`.
    #[serde(skip)]
    pub trace: Option<Vec<[u32; 4]>>,
    /// RAM the channel has written since the machine last took this list
    /// (`[start, end)` ranges): the processor's instruction cache must
    /// forget what it holds from there.
    #[serde(skip)]
    pub wrote: Vec<(u32, u32)>,
}

/// Read-only memory a channel can fetch descriptors and output data from
/// besides RAM: (base address, bytes). The Beige G3's ROM plays its start-up
/// chime with a program and samples that sit in the ROM itself.
pub type Rom<'a> = Option<(u32, &'a [u8])>;

/// The bytes at `a` in RAM, or else in the ROM.
fn view<'a>(mem: &'a [u8], rom: Rom<'a>, a: u32, len: usize) -> Option<&'a [u8]> {
    let i = a as usize;
    if let Some(s) = mem.get(i..i + len) {
        return Some(s);
    }
    let (base, bytes) = rom?;
    let o = a.checked_sub(base)? as usize;
    bytes.get(o..o + len)
}

fn le16(mem: &[u8], a: usize) -> Option<u16> {
    Some(u16::from_le_bytes(mem.get(a..a + 2)?.try_into().ok()?))
}

impl Channel {
    pub fn new() -> Channel {
        Channel::default()
    }

    /// Note a write of `len` bytes of RAM at `a`.
    fn note(&mut self, a: usize, len: usize) {
        let (lo, hi) = (a as u32, (a + len) as u32);
        match self.wrote.last_mut() {
            Some(last) if lo <= last.1 && hi >= last.0 => {
                *last = (last.0.min(lo), last.1.max(hi));
            }
            _ => self.wrote.push((lo, hi)),
        }
    }

    /// ChannelStatus: the channel's bits, and in the low byte the
    /// device's status bits together with the ones software set through
    /// ChannelControl.
    pub fn status(&self, dev: &dyn DmaDevice) -> u32 {
        (self.status & 0xFFFF) | u32::from(dev.dma_status())
    }

    /// The channel's own status bits, without the device's (diagnostics).
    pub fn raw_status(&self) -> u32 {
        self.status
    }

    pub fn running(&self) -> bool {
        self.status & (status::RUN | status::PAUSE | status::DEAD | status::ACTIVE)
            == status::RUN | status::ACTIVE
    }

    /// Read a register (its value; the bus byte-swaps it).
    pub fn read(&self, off: u32, dev: &dyn DmaDevice) -> u32 {
        match off & 0xFC {
            reg::CONTROL => 0,
            reg::STATUS => self.status(dev),
            reg::COMMAND_PTR_LO => self.command_ptr,
            reg::INTERRUPT_SELECT => self.interrupt_select,
            reg::BRANCH_SELECT => self.branch_select,
            reg::WAIT_SELECT => self.wait_select,
            o => self.latched[(o / 4) as usize & 15],
        }
    }

    /// Write a register, then run the channel as far as it goes.
    pub fn write(&mut self, off: u32, v: u32, mem: &mut [u8], dev: &mut dyn DmaDevice) {
        self.write_rom(off, v, mem, None, dev);
    }

    /// [`Channel::write`] for a channel that can also read from a ROM.
    pub fn write_rom(
        &mut self,
        off: u32,
        v: u32,
        mem: &mut [u8],
        rom: Rom<'_>,
        dev: &mut dyn DmaDevice,
    ) {
        match off & 0xFC {
            reg::CONTROL => {
                if let Some(t) = self.trace.as_mut() {
                    t.push([0xFFFF_FFFF, v, self.command_ptr, 0]);
                }
                let (mask, value) = (v >> 16, v & 0xFFFF);
                let old = self.status;
                // Only the bits the mask names change.
                let mut s = (old & !mask) | (value & mask);
                // ACTIVE and BT are not written here. The low byte is: its
                // bits are general-purpose status bits that descriptors
                // test (the Mac OS sound driver sets bit 0 to make its
                // looping program branch to a STOP).
                s = (s & 0xF8FF) | (old & (status::ACTIVE | status::BT));
                if s & status::RUN == 0 {
                    // Clearing RUN stops the channel and clears DEAD.
                    s &= !(status::ACTIVE | status::DEAD | status::PAUSE | status::WAKE);
                    self.done = 0;
                } else if old & status::RUN == 0 {
                    // Starting: the program begins at the command pointer.
                    dev.dma_start();
                    s |= status::ACTIVE;
                    s &= !status::DEAD;
                    self.done = 0;
                }
                if s & status::WAKE != 0 {
                    // WAKE restarts an idle (stopped) program and clears itself.
                    s &= !status::WAKE;
                    if s & (status::RUN | status::DEAD) == status::RUN {
                        s |= status::ACTIVE;
                    }
                }
                if s & status::PAUSE != 0 {
                    s &= !status::ACTIVE;
                } else if old & status::PAUSE != 0
                    && s & (status::RUN | status::DEAD) == status::RUN
                {
                    s |= status::ACTIVE;
                }
                self.status = s;
                if s & status::FLUSH != 0 {
                    // FLUSH: what was transferred so far is accounted for in
                    // the descriptor; the bit clears when that is done.
                    self.flush(mem, dev);
                    self.status &= !status::FLUSH;
                }
            }
            reg::STATUS => {}
            reg::COMMAND_PTR_LO => {
                // A channel that is not executing takes a new command
                // pointer, also with RUN still set: the Mac OS ATA Manager
                // reloads it after a STOP and restarts with WAKE when a
                // transfer needs more than one descriptor list.
                if self.status & status::ACTIVE == 0 {
                    self.command_ptr = v & !0xF;
                    self.done = 0;
                }
            }
            reg::INTERRUPT_SELECT => self.interrupt_select = v & 0x00FF_00FF,
            reg::BRANCH_SELECT => self.branch_select = v & 0x00FF_00FF,
            reg::WAIT_SELECT => self.wait_select = v & 0x00FF_00FF,
            o => self.latched[(o / 4) as usize & 15] = v,
        }
        self.run_rom(mem, rom, dev);
    }

    /// Write the residual count and status of the descriptor in progress.
    fn flush(&mut self, mem: &mut [u8], dev: &dyn DmaDevice) {
        let at = self.command_ptr as usize;
        let (Some(req), Some(command)) = (le16(mem, at), le16(mem, at + 2)) else {
            return;
        };
        if command >> 12 <= cmd::INPUT_LAST && self.status & status::ACTIVE != 0 {
            let res = u32::from(req).saturating_sub(self.done) as u16;
            let st = self.status(dev) as u16;
            mem[at + 12..at + 14].copy_from_slice(&res.to_le_bytes());
            mem[at + 14..at + 16].copy_from_slice(&st.to_le_bytes());
            self.note(at + 12, 4);
        }
    }

    /// A two-bit condition field against a select register (mask in bits
    /// 23-16, value in bits 7-0): 0 never, 1 if the masked status bits match,
    /// 2 if they do not, 3 always.
    fn condition(&self, field: u16, select: u32, dev: &dyn DmaDevice) -> bool {
        let (mask, value) = ((select >> 16) & 0xFF, select & 0xFF);
        let hit = self.status(dev) & mask == value & mask;
        match field & 3 {
            0 => false,
            1 => hit,
            2 => !hit,
            _ => true,
        }
    }

    /// Run descriptors until the channel has to wait for its device, stops,
    /// or dies. Called after register writes and whenever the device has new
    /// data or room.
    pub fn run(&mut self, mem: &mut [u8], dev: &mut dyn DmaDevice) {
        self.run_rom(mem, None, dev);
    }

    /// [`Channel::run`] for a channel that can also take descriptors and
    /// output data from a ROM (nothing is written back to a descriptor
    /// there).
    pub fn run_rom(&mut self, mem: &mut [u8], rom: Rom<'_>, dev: &mut dyn DmaDevice) {
        // A bound on descriptors per call: a program that loops on NOPs must
        // not hang the emulator.
        for _ in 0..4096 {
            if !self.running() {
                return;
            }
            let at = self.command_ptr as usize;
            let Some(d) = view(mem, rom, self.command_ptr, 16) else {
                // A descriptor outside memory: the channel dies.
                self.status = (self.status | status::DEAD) & !status::ACTIVE;
                return;
            };
            let (req, command, address, cmd_dep) = (
                u16::from_le_bytes([d[0], d[1]]),
                u16::from_le_bytes([d[2], d[3]]),
                u32::from_le_bytes([d[4], d[5], d[6], d[7]]),
                u32::from_le_bytes([d[8], d[9], d[10], d[11]]),
            );
            let op = command >> 12;
            let key = (command >> 8) & 7;
            match op {
                cmd::OUTPUT_MORE | cmd::OUTPUT_LAST | cmd::INPUT_MORE | cmd::INPUT_LAST => {
                    let input = op >= cmd::INPUT_MORE;
                    let total = u32::from(req);
                    while self.done < total {
                        let a = address.wrapping_add(self.done);
                        let n = (total - self.done) as usize;
                        let moved = if input {
                            match mem.get_mut(a as usize..a as usize + n) {
                                Some(span) => {
                                    let moved = dev.dma_read(span);
                                    self.note(a as usize, moved);
                                    moved
                                }
                                None => {
                                    self.status = (self.status | status::DEAD) & !status::ACTIVE;
                                    return;
                                }
                            }
                        } else {
                            match view(mem, rom, a, n) {
                                Some(span) => dev.dma_write(span),
                                None => {
                                    self.status = (self.status | status::DEAD) & !status::ACTIVE;
                                    return;
                                }
                            }
                        };
                        if moved == 0 {
                            break;
                        }
                        self.done += moved as u32;
                    }
                    if self.done < total && !dev.dma_done() {
                        // The device has nothing more for now: wait for it.
                        return;
                    }
                    if self.done == 0 && total != 0 && !dev.dma_done() {
                        return;
                    }
                    let res = (total - self.done) as u16;
                    if res == 0 && matches!(op, cmd::OUTPUT_LAST | cmd::INPUT_LAST) {
                        dev.dma_terminal_count();
                    }
                    dev.dma_descriptor_done();
                    if !self.finish(mem, dev, at, command, cmd_dep, Some(res)) {
                        return;
                    }
                }
                cmd::STORE_QUAD | cmd::LOAD_QUAD => {
                    // Key 6 is system memory (the only place modelled); the
                    // count's low three bits give 1, 2 or 4 bytes.
                    let len = match req & 7 {
                        4.. => 4,
                        2 | 3 => 2,
                        _ => 1,
                    };
                    let a = address as usize;
                    // RAM, or else one of the device's own registers (the
                    // Mac OS sound program loads the codec's frame count).
                    // A descriptor held by its wait condition has made its
                    // access already (`done`): a second store to a device's
                    // command register would give the command again.
                    let ok = self.done != 0
                        || key == 6
                            && if op == cmd::STORE_QUAD {
                                match mem.get_mut(a..a + len) {
                                    Some(d) => {
                                        d.copy_from_slice(&cmd_dep.to_le_bytes()[..len]);
                                        self.note(a, len);
                                        true
                                    }
                                    None => dev.quad_write(address, len, cmd_dep),
                                }
                            } else {
                                let v = match mem.get(a..a + len) {
                                    Some(d) => {
                                        let mut v = [0u8; 4];
                                        v[..len].copy_from_slice(d);
                                        Some(v)
                                    }
                                    None => dev.quad_read(address, len).map(u32::to_le_bytes),
                                };
                                if let (Some(v), Some(d)) = (v, mem.get_mut(at + 8..at + 12)) {
                                    d.copy_from_slice(&v);
                                    self.note(at + 8, 4);
                                }
                                v.is_some()
                            };
                    if !ok {
                        self.status = (self.status | status::DEAD) & !status::ACTIVE;
                        return;
                    }
                    self.done = 1;
                    // Quad commands do not branch: the cmdDep field is data.
                    if !self.finish(mem, dev, at, command & !0x000C, 0, Some(0)) {
                        return;
                    }
                }
                cmd::NOP => {
                    if !self.finish(mem, dev, at, command, cmd_dep, None) {
                        return;
                    }
                }
                _ => {
                    // STOP (and the reserved commands): the program is idle
                    // until WAKE or a new RUN.
                    self.status &= !status::ACTIVE;
                    return;
                }
            }
        }
    }

    /// Complete the descriptor at `at`: write back the residual count and
    /// status, then wait, interrupt and branch as its condition fields say.
    /// False while its wait condition holds the channel on it.
    fn finish(
        &mut self,
        mem: &mut [u8],
        dev: &dyn DmaDevice,
        at: usize,
        command: u16,
        branch_to: u32,
        res: Option<u16>,
    ) -> bool {
        let (i, b, w) = (command >> 4, command >> 2, command);
        if self.condition(w, self.wait_select, dev) {
            // The wait condition holds the channel on this descriptor; it is
            // looked at again when the device status changes.
            return false;
        }
        let branch = self.condition(b, self.branch_select, dev);
        if branch {
            self.status |= status::BT;
        } else {
            self.status &= !status::BT;
        }
        let st = self.status(dev) as u16;
        // A descriptor in ROM takes no result.
        if let Some(d) = mem.get_mut(at..at + 16) {
            if let Some(res) = res {
                d[12..14].copy_from_slice(&res.to_le_bytes());
            }
            d[14..16].copy_from_slice(&st.to_le_bytes());
            self.note(at + 12, 4);
        }
        if self.condition(i, self.interrupt_select, dev) {
            self.irq = true;
        }
        self.descriptors += 1;
        if let Some(t) = self.trace.as_mut() {
            let d = |o: usize| {
                mem.get(at + o..at + o + 4)
                    .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            };
            t.push([at as u32, d(0), d(4), d(8)]);
        }
        self.done = 0;
        self.command_ptr = if branch {
            branch_to & !0xF
        } else {
            self.command_ptr.wrapping_add(16)
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(mem: &[u8], a: usize) -> Option<u32> {
        Some(u32::from_le_bytes(mem.get(a..a + 4)?.try_into().ok()?))
    }

    /// A device with a queue of bytes to give, a sink for bytes it takes,
    /// and a status byte.
    #[derive(Default)]
    struct Dev {
        give: Vec<u8>,
        want: usize,
        taken: Vec<u8>,
        done: bool,
        status: u8,
        /// A register of the device at bus address 0xF000_0050.
        register: u32,
    }

    impl DmaDevice for Dev {
        fn dma_read(&mut self, buf: &mut [u8]) -> usize {
            let n = buf.len().min(self.give.len());
            buf[..n].copy_from_slice(&self.give[..n]);
            self.give.drain(..n);
            n
        }
        fn dma_write(&mut self, buf: &[u8]) -> usize {
            let n = buf.len().min(self.want);
            self.taken.extend_from_slice(&buf[..n]);
            self.want -= n;
            n
        }
        fn dma_done(&self) -> bool {
            self.done
        }
        fn dma_status(&self) -> u8 {
            self.status
        }
        fn quad_read(&mut self, address: u32, len: usize) -> Option<u32> {
            (address == 0xF000_0050 && len == 4).then_some(self.register)
        }
        fn quad_write(&mut self, address: u32, len: usize, value: u32) -> bool {
            if address == 0xF000_0050 && len == 4 {
                self.register = value;
            }
            address == 0xF000_0050 && len == 4
        }
    }

    /// Store a descriptor at `at`.
    fn desc(mem: &mut [u8], at: usize, command: u16, req: u16, address: u32, cmd_dep: u32) {
        mem[at..at + 2].copy_from_slice(&req.to_le_bytes());
        mem[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
        mem[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        mem[at + 8..at + 12].copy_from_slice(&cmd_dep.to_le_bytes());
        mem[at + 12..at + 16].copy_from_slice(&[0xEE; 4]);
    }

    fn res_status(mem: &[u8], at: usize) -> (u16, u16) {
        (le16(mem, at + 12).unwrap(), le16(mem, at + 14).unwrap())
    }

    const RUN: u32 = (status::RUN << 16) | status::RUN;
    const STOP: u32 = status::RUN << 16;
    const INT_ALWAYS: u16 = 3 << 4;
    const BR_ALWAYS: u16 = 3 << 2;

    fn start(ch: &mut Channel, mem: &mut [u8], dev: &mut Dev, at: u32) {
        ch.write(reg::COMMAND_PTR_LO, at, mem, dev);
        ch.write(reg::CONTROL, RUN, mem, dev);
    }

    #[test]
    fn input_descriptors_fill_memory_and_report_residual_counts() {
        let mut mem = vec![0u8; 0x4000];
        let mut dev = Dev {
            give: (0..700u32).map(|i| i as u8).collect(),
            done: true,
            ..Dev::default()
        };
        let mut ch = Channel::new();
        desc(&mut mem, 0x100, cmd::INPUT_MORE << 12, 512, 0x1000, 0);
        desc(
            &mut mem,
            0x110,
            (cmd::INPUT_LAST << 12) | INT_ALWAYS,
            512,
            0x1200,
            0,
        );
        desc(&mut mem, 0x120, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        // 512 bytes into the first buffer, the remaining 188 into the second.
        assert!((0..512).all(|i| mem[0x1000 + i] == i as u8));
        assert!((0..188).all(|i| mem[0x1200 + i] == (512 + i) as u8));
        assert_eq!(mem[0x1200 + 188], 0, "nothing past the data");
        assert_eq!(res_status(&mem, 0x100).0, 0);
        assert_eq!(
            res_status(&mem, 0x110).0,
            512 - 188,
            "resCount of the short one"
        );
        // xferStatus: RUN and ACTIVE at the time.
        assert_eq!(
            u32::from(res_status(&mem, 0x110).1) & 0xFF00,
            status::RUN | status::ACTIVE
        );
        assert!(ch.irq, "the INPUT_LAST asked for an interrupt");
        // The program reached STOP: idle, command pointer on the STOP.
        assert_eq!(ch.command_ptr, 0x120);
        assert_eq!(ch.read(reg::STATUS, &dev) & 0xFF00, status::RUN);
        assert_eq!(ch.descriptors, 2);
        assert_eq!(ch.read(reg::COMMAND_PTR_LO, &dev), 0x120);
    }

    #[test]
    fn output_descriptors_feed_the_device_and_wait_for_it() {
        let mut mem = vec![0u8; 0x4000];
        for i in 0..1024 {
            mem[0x2000 + i] = (i * 7) as u8;
        }
        let mut dev = Dev {
            want: 300,
            ..Dev::default()
        };
        let mut ch = Channel::new();
        desc(&mut mem, 0x100, cmd::OUTPUT_MORE << 12, 512, 0x2000, 0);
        desc(&mut mem, 0x110, cmd::OUTPUT_LAST << 12, 512, 0x2200, 0);
        desc(&mut mem, 0x120, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        // The device took 300 bytes and is not done: the channel waits on
        // the first descriptor, still active, nothing written back.
        assert_eq!(dev.taken.len(), 300);
        assert_eq!(ch.command_ptr, 0x100);
        assert!(ch.running());
        assert_eq!(res_status(&mem, 0x100), (0xEEEE, 0xEEEE));
        assert!(!ch.irq);
        // The device wants the rest.
        dev.want = 724;
        dev.done = true;
        ch.run(&mut mem, &mut dev);
        assert_eq!(dev.taken.len(), 1024);
        assert!(dev
            .taken
            .iter()
            .enumerate()
            .all(|(i, b)| *b == (i * 7) as u8));
        assert_eq!(res_status(&mem, 0x100).0, 0);
        assert_eq!(res_status(&mem, 0x110).0, 0);
        assert!(!ch.running(), "stopped at STOP");
        // A device that ends early leaves a residual count.
        let mut dev = Dev {
            want: 100,
            done: true,
            ..Dev::default()
        };
        let mut ch = Channel::new();
        desc(&mut mem, 0x100, cmd::OUTPUT_LAST << 12, 512, 0x2000, 0);
        desc(&mut mem, 0x110, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_eq!(res_status(&mem, 0x100).0, 412);
    }

    #[test]
    fn quad_commands_store_and_load_memory() {
        let mut mem = vec![0u8; 0x4000];
        let mut dev = Dev::default();
        let mut ch = Channel::new();
        // Key 6 = system memory.
        let key = 6 << 8;
        desc(
            &mut mem,
            0x100,
            (cmd::STORE_QUAD << 12) | key,
            4,
            0x3000,
            0xCAFE_F00D,
        );
        desc(
            &mut mem,
            0x110,
            (cmd::STORE_QUAD << 12) | key,
            2,
            0x3010,
            0x1234_5678,
        );
        desc(
            &mut mem,
            0x120,
            (cmd::STORE_QUAD << 12) | key,
            1,
            0x3020,
            0xAABB_CCDD,
        );
        mem[0x3030..0x3034].copy_from_slice(&0x0BAD_BEEFu32.to_le_bytes());
        desc(&mut mem, 0x130, (cmd::LOAD_QUAD << 12) | key, 4, 0x3030, 0);
        desc(
            &mut mem,
            0x140,
            (cmd::LOAD_QUAD << 12) | key,
            2,
            0x3030,
            0x7777_7777,
        );
        desc(&mut mem, 0x150, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_eq!(le32(&mem, 0x3000), Some(0xCAFE_F00D));
        assert_eq!(&mem[0x3010..0x3014], &[0x78, 0x56, 0, 0], "two bytes");
        assert_eq!(&mem[0x3020..0x3024], &[0xDD, 0, 0, 0], "one byte");
        assert_eq!(
            le32(&mem, 0x138),
            Some(0x0BAD_BEEF),
            "LOAD_QUAD fills cmdDep"
        );
        assert_eq!(le32(&mem, 0x148), Some(0x0000_BEEF));
        assert_eq!(ch.command_ptr, 0x150);
        // Another key is not system memory: the channel dies.
        let mut ch = Channel::new();
        desc(
            &mut mem,
            0x100,
            (cmd::STORE_QUAD << 12) | (5 << 8),
            4,
            0x3000,
            1,
        );
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_ne!(ch.read(reg::STATUS, &dev) & status::DEAD, 0);
        assert!(!ch.running());
    }

    /// The Beige G3's ROM plays its start-up chime with a program and
    /// samples that are in the ROM: descriptors and output data come from
    /// there, and nothing is written back.
    #[test]
    fn a_program_and_its_output_data_can_sit_in_rom() {
        let mut mem = vec![0u8; 0x1000];
        let mut rom = vec![0u8; 0x400];
        desc(&mut rom, 0x100, cmd::OUTPUT_MORE << 12, 8, 0xFFF0_0200, 0);
        desc(
            &mut rom,
            0x110,
            (cmd::OUTPUT_LAST << 12) | INT_ALWAYS,
            4,
            0x80,
            0,
        );
        desc(&mut rom, 0x120, cmd::STOP << 12, 0, 0, 0);
        rom[0x200..0x208].copy_from_slice(b"ROMBYTES");
        mem[0x80..0x84].copy_from_slice(b"ram!");
        let image = rom.clone();
        let view = Some((0xFFF0_0000, &image[..]));
        let mut dev = Dev {
            want: 100,
            ..Dev::default()
        };
        let mut ch = Channel::new();
        ch.write_rom(reg::COMMAND_PTR_LO, 0xFFF0_0100, &mut mem, view, &mut dev);
        ch.write_rom(reg::CONTROL, RUN, &mut mem, view, &mut dev);
        assert_eq!(dev.taken, b"ROMBYTESram!");
        assert!(ch.irq);
        assert_eq!(ch.command_ptr, 0xFFF0_0120, "at the STOP");
        assert_eq!(ch.status(&dev) & (status::ACTIVE | status::DEAD), 0);
        assert_eq!(ch.descriptors, 2);
        // Without the ROM the same program is outside memory: dead.
        let mut ch = Channel::new();
        ch.write(reg::COMMAND_PTR_LO, 0xFFF0_0100, &mut mem, &mut dev);
        ch.write(reg::CONTROL, RUN, &mut mem, &mut dev);
        assert_ne!(ch.status(&dev) & status::DEAD, 0);
        // Input never goes to the ROM.
        let mut ch = Channel::new();
        desc(&mut mem, 0x100, cmd::INPUT_LAST << 12, 4, 0xFFF0_0200, 0);
        dev.give = vec![1, 2, 3, 4];
        ch.write_rom(reg::COMMAND_PTR_LO, 0x100, &mut mem, view, &mut dev);
        ch.write_rom(reg::CONTROL, RUN, &mut mem, view, &mut dev);
        assert_ne!(ch.status(&dev) & status::DEAD, 0);
    }

    /// The Mac OS sound driver's program loads the codec's frame counter
    /// (a device register, not RAM) into a descriptor, and software sets
    /// status bit 0 through ChannelControl for descriptors to test.
    #[test]
    fn quad_commands_reach_device_registers_and_software_sets_status_bits() {
        let mut mem = vec![0u8; 0x1000];
        let mut dev = Dev {
            register: 0x0001_2345,
            ..Dev::default()
        };
        let key = 6 << 8;
        desc(
            &mut mem,
            0x100,
            (cmd::LOAD_QUAD << 12) | key,
            4,
            0xF000_0050,
            0,
        );
        desc(
            &mut mem,
            0x110,
            (cmd::STORE_QUAD << 12) | key,
            4,
            0xF000_0050,
            0xABCD,
        );
        // Branch to 0x200 if status bit 0 is set, else go on.
        desc(&mut mem, 0x120, (cmd::NOP << 12) | (1 << 2), 0, 0, 0x200);
        desc(&mut mem, 0x130, cmd::STOP << 12, 0, 0, 0);
        desc(&mut mem, 0x200, cmd::STOP << 12, 0, 0, 0);
        let mut ch = Channel::new();
        ch.write(reg::BRANCH_SELECT, 0x0001_0001, &mut mem, &mut dev);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_eq!(le32(&mem, 0x108), Some(0x0001_2345), "the register's value");
        assert_eq!(dev.register, 0xABCD);
        assert_eq!(ch.command_ptr, 0x130, "bit 0 clear: no branch");
        // Software sets bit 0 (mask and value in ChannelControl) and runs
        // the program again: the branch is taken.
        ch.write(reg::CONTROL, STOP, &mut mem, &mut dev);
        ch.write(reg::CONTROL, 0x0001_0001, &mut mem, &mut dev);
        assert_eq!(ch.status(&dev) & 0xFF, 1);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_eq!(ch.command_ptr, 0x200);
        // Clearing everything clears the bit too (the branch-taken flag is
        // the channel's own).
        ch.write(reg::CONTROL, 0xFFFF_0000, &mut mem, &mut dev);
        assert_eq!(ch.status(&dev) & !status::BT, 0);
        // A quad command to an address nobody answers kills the channel.
        desc(
            &mut mem,
            0x100,
            (cmd::LOAD_QUAD << 12) | key,
            4,
            0xF000_0060,
            0,
        );
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_ne!(ch.status(&dev) & status::DEAD, 0);
    }

    #[test]
    fn branches_interrupts_and_waits_follow_the_device_status() {
        let mut mem = vec![0u8; 0x4000];
        let mut dev = Dev {
            status: 0x01,
            ..Dev::default()
        };
        let mut ch = Channel::new();
        // Branch if status bit 0 is set; interrupt if bit 1 is set.
        ch.write(reg::BRANCH_SELECT, 0x0001_0001, &mut mem, &mut dev);
        ch.write(reg::INTERRUPT_SELECT, 0x0002_0002, &mut mem, &mut dev);
        assert_eq!(ch.read(reg::BRANCH_SELECT, &dev), 0x0001_0001);
        // NOP: branch if the condition holds (b = 1), interrupt if it holds (i = 1).
        desc(
            &mut mem,
            0x100,
            (cmd::NOP << 12) | (1 << 4) | (1 << 2),
            0,
            0,
            0x200,
        );
        desc(&mut mem, 0x110, cmd::STOP << 12, 0, 0, 0);
        // At the branch target: branch if the condition does not hold (b = 2).
        desc(&mut mem, 0x200, (cmd::NOP << 12) | (2 << 2), 0, 0, 0x300);
        desc(
            &mut mem,
            0x210,
            (cmd::NOP << 12) | INT_ALWAYS | BR_ALWAYS,
            0,
            0,
            0x400,
        );
        desc(&mut mem, 0x400, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        // Bit 0 set: the first branch is taken (BT in its xferStatus), no
        // interrupt from it (bit 1 clear); the second is not taken; the third
        // interrupts and branches always.
        assert_ne!(u32::from(res_status(&mem, 0x100).1) & status::BT, 0);
        assert_eq!(u32::from(res_status(&mem, 0x200).1) & status::BT, 0);
        assert_eq!(res_status(&mem, 0x100).0, 0xEEEE, "a NOP has no resCount");
        assert_eq!(ch.command_ptr, 0x400);
        assert!(ch.irq);
        assert_eq!(res_status(&mem, 0x110), (0xEEEE, 0xEEEE), "skipped");
        // The device status byte shows in ChannelStatus.
        assert_eq!(ch.read(reg::STATUS, &dev) & 0xFF, 0x01);

        // A wait condition holds the channel until the device status changes.
        let mut ch = Channel::new();
        ch.write(reg::WAIT_SELECT, 0x0080_0080, &mut mem, &mut dev);
        desc(&mut mem, 0x100, (cmd::NOP << 12) | 2, 0, 0, 0); // wait while bit 7 is clear
        desc(&mut mem, 0x110, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        assert_eq!(ch.command_ptr, 0x100);
        assert!(ch.running(), "waiting");
        dev.status = 0x80;
        ch.run(&mut mem, &mut dev);
        assert_eq!(ch.command_ptr, 0x110);
        assert!(!ch.running());
    }

    #[test]
    fn run_pause_wake_flush_and_dead_behave() {
        let mut mem = vec![0u8; 0x4000];
        let mut dev = Dev {
            give: vec![0x55; 100],
            ..Dev::default()
        };
        let mut ch = Channel::new();
        desc(&mut mem, 0x100, cmd::INPUT_LAST << 12, 512, 0x1000, 0);
        desc(&mut mem, 0x110, cmd::STOP << 12, 0, 0, 0);
        start(&mut ch, &mut mem, &mut dev, 0x100);
        // 100 of 512 bytes arrived; the device is not done: waiting.
        assert!(ch.running());
        assert_eq!(mem[0x1000 + 99], 0x55);
        // The command pointer cannot be changed while the channel runs.
        ch.write(reg::COMMAND_PTR_LO, 0x900, &mut mem, &mut dev);
        assert_eq!(ch.command_ptr, 0x100);
        // PAUSE takes it out of the active state; clearing PAUSE resumes.
        ch.write(
            reg::CONTROL,
            (status::PAUSE << 16) | status::PAUSE,
            &mut mem,
            &mut dev,
        );
        assert!(!ch.running());
        assert_ne!(ch.read(reg::STATUS, &dev) & status::PAUSE, 0);
        dev.give = vec![0x66; 50];
        ch.run(&mut mem, &mut dev);
        assert_eq!(mem[0x1000 + 100], 0, "a paused channel moves nothing");
        ch.write(reg::CONTROL, status::PAUSE << 16, &mut mem, &mut dev);
        assert!(ch.running());
        assert_eq!(mem[0x1000 + 149], 0x66);
        // FLUSH writes the residual count of the unfinished descriptor and
        // clears itself.
        ch.write(
            reg::CONTROL,
            (status::FLUSH << 16) | status::FLUSH,
            &mut mem,
            &mut dev,
        );
        assert_eq!(res_status(&mem, 0x100).0, 512 - 150);
        assert_eq!(ch.read(reg::STATUS, &dev) & status::FLUSH, 0);
        assert_eq!(ch.command_ptr, 0x100, "still on it");
        // Clearing RUN stops the channel; a new RUN starts over.
        ch.write(reg::CONTROL, STOP, &mut mem, &mut dev);
        assert_eq!(ch.read(reg::STATUS, &dev) & 0xFF00, 0);
        // A program that runs off the end of memory kills the channel.
        ch.write(reg::COMMAND_PTR_LO, 0x3FF0, &mut mem, &mut dev);
        desc(&mut mem, 0x3FF0, cmd::NOP << 12, 0, 0, 0);
        ch.write(reg::CONTROL, RUN, &mut mem, &mut dev);
        assert_ne!(ch.read(reg::STATUS, &dev) & status::DEAD, 0);
        assert!(!ch.running());
        // RUN cleared clears DEAD.
        ch.write(reg::CONTROL, STOP, &mut mem, &mut dev);
        assert_eq!(ch.read(reg::STATUS, &dev) & status::DEAD, 0);
        // WAKE restarts a program that sits on a STOP.
        ch.write(reg::COMMAND_PTR_LO, 0x110, &mut mem, &mut dev);
        ch.write(reg::CONTROL, RUN, &mut mem, &mut dev);
        assert!(!ch.running(), "on the STOP");
        desc(&mut mem, 0x110, cmd::NOP << 12, 0, 0, 0);
        desc(&mut mem, 0x120, cmd::STOP << 12, 0, 0, 0);
        ch.write(
            reg::CONTROL,
            (status::WAKE << 16) | status::WAKE,
            &mut mem,
            &mut dev,
        );
        assert_eq!(ch.command_ptr, 0x120);
        assert_eq!(
            ch.read(reg::STATUS, &dev) & status::WAKE,
            0,
            "WAKE clears itself"
        );
        // The latching registers read back.
        ch.write(reg::TRANSFER_MODES, 0x1234, &mut mem, &mut dev);
        ch.write(reg::DATA2_PTR_LO, 0x5678, &mut mem, &mut dev);
        assert_eq!(ch.read(reg::TRANSFER_MODES, &dev), 0x1234);
        assert_eq!(ch.read(reg::DATA2_PTR_LO, &dev), 0x5678);
    }
}
