//! UniNorth's FireWire controller (`106B:0018`, class `0C0010`: an
//! OHCI-1394 host) on the internal PCI bus, with nothing on its cable.
//!
//! What is modelled is the part software touches before it has anything
//! to say to another node: the identification registers, the set/clear
//! register pairs, a soft reset, the PHY's registers through `PhyControl`,
//! and a bus reset, which on an empty bus ends at once with this node as
//! the root, its one self-ID packet in the buffer software named, and the
//! `busReset` and `selfIDComplete` events. A packet given to one of the
//! two asynchronous transmit contexts is taken and completed as an empty
//! bus completes it: a PHY packet or a broadcast is sent
//! (`ack_complete`), a packet for another node gets no acknowledgement
//! (`evt_missing_ack`). Nothing is ever received, the isochronous
//! contexts never run, and the cycle timer only moves when it is read.
//!
//! Apple's Open Firmware (4.2.8f1) drives all of this at start-up when
//! UniNorth's revision is 7 or more: it writes the GUID (the registers
//! are empty until then: there is no serial ROM), tests the PHY by
//! writing its registers 5 and 2, resets the bus and sends a request to
//! look for a disk in target mode. On an earlier UniNorth it writes the
//! GUID, stops the controller's clock and makes no `firewire` node.
//!
//! Registers are little-endian words, offsets from base address register
//! 0 (OHCI 1.1, chapter 5 onwards):
//! `0x000` version, `0x01C` bus ID (`"1394"`), `0x020` bus options,
//! `0x024`/`0x028` the GUID, `0x050`/`0x054` `HCControl` set and clear,
//! `0x064` self-ID buffer, `0x068` self-ID count, `0x080`-`0x08C` the
//! interrupt event and mask pairs, `0x0E0`/`0x0E4` `LinkControl`,
//! `0x0E8` node ID, `0x0EC` `PhyControl`, `0x0F0` the cycle timer,
//! `0x180` onwards the DMA contexts.

/// The register window (base address register 0).
pub const BAR_SIZE: u32 = 0x1000;
/// The OpenPIC source (the `interrupts` property Open Firmware gives the
/// `firewire` node).
pub const IRQ: u32 = 0x28;

const VERSION: usize = 0x000;
const BUS_ID: usize = 0x01C;
const BUS_OPTIONS: usize = 0x020;
const GUID_HI: usize = 0x024;
const GUID_LO: usize = 0x028;
const HC_CONTROL: usize = 0x050;
const SELF_ID_BUFFER: usize = 0x064;
const SELF_ID_COUNT: usize = 0x068;
/// The asynchronous transmit contexts: requests and responses. Each has
/// `ContextControl` set and clear, and `CommandPtr` at `+0xC`.
const AT_REQUEST: usize = 0x180;
const AT_RESPONSE: usize = 0x1A0;
const INT_EVENT: usize = 0x080;
const INT_MASK: usize = 0x088;
const ISO_XMIT_MASK: usize = 0x098;
const ISO_RECV_MASK: usize = 0x0A8;
const LINK_CONTROL: usize = 0x0E0;
const NODE_ID: usize = 0x0E8;
const PHY_CONTROL: usize = 0x0EC;
const CYCLE_TIMER: usize = 0x0F0;

/// `HCControl` bits.
const SOFT_RESET: u32 = 1 << 16;
const LINK_ENABLE: u32 = 1 << 17;
/// `IntEvent` bits.
const REQ_TX_COMPLETE: u32 = 1 << 0;
const RESP_TX_COMPLETE: u32 = 1 << 1;
pub const SELF_ID_COMPLETE: u32 = 1 << 16;
pub const BUS_RESET: u32 = 1 << 17;
const MASTER_ENABLE: u32 = 1 << 31;
/// `LinkControl`: receive self-ID packets.
const RCV_SELF_ID: u32 = 1 << 9;

/// `ContextControl` bits.
const CTX_RUN: u32 = 1 << 15;
const CTX_WAKE: u32 = 1 << 12;
const CTX_ACTIVE: u32 = 1 << 10;
/// Event codes a transmitted packet ends with (OHCI 1.1, table 3-2).
const EVT_MISSING_ACK: u32 = 0x03;
const ACK_COMPLETE: u32 = 0x11;

/// Isochronous contexts of each direction.
const ISO_CONTEXTS: u32 = 4;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Firewire {
    /// The registers, one word per four bytes of the first 2 KB.
    regs: Vec<u32>,
    /// The PHY's sixteen registers (IEEE 1394a, 5.2 of the annex: bit 0
    /// of the standard is the most significant bit of the byte here).
    phy: [u8; 16],
    /// Bus resets so far (the self-ID generation).
    pub resets: u32,
}

impl Firewire {
    pub fn new() -> Firewire {
        let mut f = Firewire {
            regs: vec![0; 0x200],
            phy: [0; 16],
            resets: 0,
        };
        f.reset();
        f
    }

    /// The controller's reset (power-on and `softReset`). The GUID is
    /// not part of it: it is written once and stays.
    fn reset(&mut self) {
        let guid = [self.regs[GUID_HI / 4], self.regs[GUID_LO / 4]];
        self.regs.fill(0);
        // OHCI 1.0, no GUID ROM.
        self.regs[VERSION / 4] = 0x0001_0000;
        self.regs[BUS_ID / 4] = 0x3133_3934;
        // Isochronous and cycle-master capable, 2048-byte packets, S400.
        self.regs[BUS_OPTIONS / 4] = 0x6000_A002;
        self.regs[GUID_HI / 4] = guid[0];
        self.regs[GUID_LO / 4] = guid[1];
        // No valid node ID before the first bus reset: bus 0x3FF, node 63.
        self.regs[NODE_ID / 4] = 0x0000_FFFF;
        // The PHY: node 0; gap count 63; extended, two ports; S400; link
        // active and contender, power class 0; register 5 with the
        // watchdog off; no page selected.
        self.phy = [0; 16];
        self.phy[1] = 0x3F;
        self.phy[2] = 0xE2;
        self.phy[3] = 0x40;
        self.phy[4] = 0xC0;
    }

    /// The level of the interrupt line.
    pub fn irq(&self) -> bool {
        let mask = self.regs[INT_MASK / 4];
        mask & MASTER_ENABLE != 0 && self.regs[INT_EVENT / 4] & mask & !MASTER_ENABLE != 0
    }

    /// The set register of the set/clear pair `o` belongs to, and whether
    /// `o` is its clear register.
    fn pair(o: usize) -> Option<(usize, bool)> {
        let set = o & !4;
        let paired = matches!(
            set,
            0x050
                | 0x080
                | 0x088
                | 0x090
                | 0x098
                | 0x0A0
                | 0x0A8
                | 0x0E0
                | 0x100
                | 0x108
                | 0x110
                | 0x118
        ) || match set {
            // The asynchronous contexts and the isochronous receive
            // contexts are 32 bytes apart, the isochronous transmit
            // contexts 16; each starts with its ContextControl pair.
            0x180..=0x1FF | 0x400..=0x7FF => set & 0x18 == 0,
            0x200..=0x3FF => set & 0x08 == 0,
            _ => false,
        };
        paired.then_some((set, o & 4 != 0))
    }

    pub fn read(&mut self, o: u32) -> u32 {
        let o = (o & 0x7FC) as usize;
        match o {
            // The clear register of the events reads the events that are
            // not masked.
            0x084 => self.regs[INT_EVENT / 4] & self.regs[INT_MASK / 4],
            0x094 => self.regs[0x090 / 4] & self.regs[ISO_XMIT_MASK / 4],
            0x0A4 => self.regs[0x0A0 / 4] & self.regs[ISO_RECV_MASK / 4],
            CYCLE_TIMER => {
                // Moves a quarter of a cycle with each look: offset 0-3071
                // (24.576 MHz), cycle 0-7999, seconds 0-127.
                let t = self.regs[o / 4];
                let (mut off, mut cycle, mut sec) = (t & 0xFFF, (t >> 12) & 0x1FFF, t >> 25);
                off += 768;
                if off >= 3072 {
                    off -= 3072;
                    cycle += 1;
                    if cycle >= 8000 {
                        cycle = 0;
                        sec = (sec + 1) & 0x7F;
                    }
                }
                self.regs[o / 4] = sec << 25 | cycle << 12 | off;
                t
            }
            _ => match Self::pair(o) {
                Some((set, _)) => self.regs[set / 4],
                None => self.regs[o / 4],
            },
        }
    }

    /// A register as it reads, without the read's side effect (the cycle
    /// timer's): for merging a narrow store.
    pub fn peek(&self, o: u32) -> u32 {
        let o = (o & 0x7FC) as usize;
        match Self::pair(o) {
            Some((set, _)) => self.regs[set / 4],
            None => self.regs[o / 4],
        }
    }

    /// A store of the bytes of register `o` that `mask` selects. The
    /// other bytes of a set or clear register count as zeros (they set or
    /// clear nothing); those of a plain register keep their value.
    pub fn write_masked(&mut self, o: u32, v: u32, mask: u32, ram: &mut [u8]) {
        let plain = Self::pair((o & 0x7FC) as usize).is_none();
        let keep = if plain { self.peek(o) & !mask } else { 0 };
        self.write(o, keep | (v & mask), ram);
    }

    pub fn write(&mut self, o: u32, v: u32, ram: &mut [u8]) {
        let o = (o & 0x7FC) as usize;
        match o {
            VERSION | BUS_ID | NODE_ID | SELF_ID_COUNT => {}
            // The GUID is written once, by firmware (there is no serial
            // ROM), and is read-only after that.
            GUID_HI | GUID_LO => {
                if self.regs[o / 4] == 0 {
                    self.regs[o / 4] = v;
                }
            }
            HC_CONTROL => {
                if v & SOFT_RESET != 0 {
                    let phy = self.phy;
                    self.reset();
                    // (The PHY is not part of the controller's reset.)
                    self.phy = phy;
                    return;
                }
                self.regs[o / 4] |= v;
            }
            PHY_CONTROL => self.phy_access(v, ram),
            // The isochronous interrupt masks have a bit per context that
            // exists: software counts the contexts by writing all ones.
            ISO_XMIT_MASK | ISO_RECV_MASK => self.regs[o / 4] |= v & ((1 << ISO_CONTEXTS) - 1),
            SELF_ID_BUFFER => self.regs[o / 4] = v & !0x7FF,
            _ => match Self::pair(o) {
                Some((set, true)) => self.regs[set / 4] &= !v,
                // A context's run bit and its mode bits can be set; wake
                // (bit 12) is not kept. Run or wake starts a transmit
                // context on its program; the others never become active.
                Some((set, false)) if set >= 0x180 => {
                    self.regs[set / 4] |= v & 0xF000_8000;
                    if matches!(set, AT_REQUEST | AT_RESPONSE)
                        && v & (CTX_RUN | CTX_WAKE) != 0
                        && self.regs[set / 4] & CTX_RUN != 0
                    {
                        self.transmit(set, ram);
                    }
                }
                Some((set, false)) => self.regs[set / 4] |= v,
                None => self.regs[o / 4] = v,
            },
        }
    }

    /// Run the transmit context at `ctx` to the end of its program. A
    /// packet is one or more 16-byte descriptors (little-endian words:
    /// command and count, data address, branch address with the next
    /// block's size `Z` in its low four bits, status); an immediate one
    /// (key 2) carries the packet's header in the 16 bytes after it. The
    /// packet ends at an `OUTPUT_LAST` (command 1), whose status word gets
    /// `ContextControl` with the event code, and whose `i` bits say
    /// whether the completion is an interrupt event.
    fn transmit(&mut self, ctx: usize, ram: &mut [u8]) {
        let word = |ram: &[u8], at: usize| {
            ram.get(at..at + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let done = if ctx == AT_REQUEST {
            REQ_TX_COMPLETE
        } else {
            RESP_TX_COMPLETE
        };
        let mut ptr = self.regs[ctx / 4 + 3];
        // (A program is a few packets; the bound is against a loop.)
        for _ in 0..256 {
            if ptr & 0xF == 0 {
                break;
            }
            let mut at = (ptr & !0xF) as usize;
            let first = word(ram, at);
            // The header's first two quadlets, when it is immediate.
            let (q0, q1) = if (first >> 24) & 7 == 2 {
                (word(ram, at + 16), word(ram, at + 20))
            } else {
                let data = word(ram, at + 4) as usize;
                (word(ram, data), word(ram, data + 4))
            };
            // The last descriptor of the packet.
            let mut cmd = first;
            for _ in 0..8 {
                if cmd >> 28 != 0 {
                    break;
                }
                at += if (cmd >> 24) & 7 == 2 { 32 } else { 16 };
                cmd = word(ram, at);
            }
            let tcode = (q0 >> 4) & 0xF;
            let node = (q1 >> 16) & 0x3F;
            let code = if tcode == 0xE || node == 0x3F {
                ACK_COMPLETE
            } else {
                EVT_MISSING_ACK
            };
            let control = (self.regs[ctx / 4] & 0xFFE0) | CTX_ACTIVE | code;
            if let Some(b) = ram.get_mut(at + 12..at + 16) {
                b.copy_from_slice(&(control << 16).to_le_bytes());
            }
            self.regs[ctx / 4] = (self.regs[ctx / 4] & !0x1F) | code;
            let i = (cmd >> 20) & 3;
            if i == 3 || (i == 1 && code != ACK_COMPLETE) {
                self.regs[INT_EVENT / 4] |= done;
            }
            ptr = word(ram, at + 8);
            self.regs[ctx / 4 + 3] = ptr;
        }
    }

    /// A write to `PhyControl`: `rdReg` (bit 15) reads PHY register
    /// `regAddr` (bits 11-8) into `rdData` (23-16) with `rdAddr` (27-24)
    /// and `rdDone` (31); `wrReg` (bit 14) writes `wrData` (7-0). Both are
    /// done at once and read back clear.
    fn phy_access(&mut self, v: u32, ram: &mut [u8]) {
        let n = ((v >> 8) & 0xF) as usize;
        if v & 0x8000 != 0 {
            let data = u32::from(self.phy_read(n));
            self.regs[PHY_CONTROL / 4] = 0x8000_0000 | (n as u32) << 24 | data << 16 | (v & 0xFFF);
        } else if v & 0x4000 != 0 {
            self.regs[PHY_CONTROL / 4] = (self.regs[PHY_CONTROL / 4] & 0x7FFF_0000) | (v & 0xFFF);
            self.phy_write(n, v as u8, ram);
        }
    }

    fn phy_read(&self, n: usize) -> u8 {
        match n {
            // Physical ID (always node 0 here), root after a reset, cable
            // power present.
            0 => u8::from(self.resets > 0) << 1 | 1,
            // The selected port's status (register 8 of page 0): nothing
            // connected, port enabled bit clear.
            8..=15 if self.phy[7] >> 5 == 0 => 0,
            _ => self.phy[n],
        }
    }

    fn phy_write(&mut self, n: usize, v: u8, ram: &mut [u8]) {
        match n {
            0 | 2 | 3 => {}
            // RHB, IBR (bit 0x40: a bus reset, which reads back clear),
            // the gap count.
            1 => {
                self.phy[1] = v & !0x40;
                if v & 0x40 != 0 {
                    self.bus_reset(ram);
                }
            }
            // Register 5: ISBR (bit 0x40) is the short bus reset; the
            // event bits (0x3C) clear when written as ones.
            5 => {
                self.phy[5] = (self.phy[5] & !(v & 0x3C)) & 0x3C | (v & 0x83);
                if v & 0x40 != 0 {
                    self.bus_reset(ram);
                }
            }
            _ => self.phy[n] = v,
        }
    }

    /// A bus reset on a bus with this node alone: it becomes the root,
    /// node 0 of the local bus, and its self-ID packet is the only one.
    pub fn bus_reset(&mut self, ram: &mut [u8]) {
        self.resets = self.resets.wrapping_add(1);
        let generation = self.resets & 0xFF;
        // idValid, root, cable power, bus 0x3FF, node 0.
        self.regs[NODE_ID / 4] = 0xC800_FFC0;
        // The request filters start again after a bus reset.
        for set in [0x100, 0x108, 0x110, 0x118] {
            self.regs[set / 4] = 0;
        }
        let mut events = BUS_RESET;
        if self.regs[HC_CONTROL / 4] & LINK_ENABLE != 0
            && self.regs[LINK_CONTROL / 4] & RCV_SELF_ID != 0
        {
            // Self-ID packet 0: node 0, link active, gap count, S400,
            // contender, power class 0, both ports unconnected, no more
            // packets; then its complement. A header word comes first.
            // UniNorth stores these words big-endian, unlike every other
            // OHCI controller (and unlike its own descriptors): Apple's
            // drivers and Linux's (`QUIRK_BE_HEADERS`) read them so.
            let gap = u32::from(self.phy[1] & 0x3F);
            let packet = 0x8040_0000 | gap << 16 | 2 << 14 | 1 << 11 | 1 << 6 | 1 << 4;
            let words = [generation << 16, packet, !packet];
            let at = self.regs[SELF_ID_BUFFER / 4] as usize;
            if let Some(buf) = ram.get_mut(at..at + 12) {
                for (k, w) in words.iter().enumerate() {
                    buf[4 * k..4 * k + 4].copy_from_slice(&w.to_be_bytes());
                }
            }
            self.regs[SELF_ID_COUNT / 4] = generation << 16 | 12;
            events |= SELF_ID_COMPLETE;
        }
        self.regs[INT_EVENT / 4] |= events;
    }
}

impl Default for Firewire {
    fn default() -> Self {
        Firewire::new()
    }
}
