//! Apple's GMAC Ethernet controller (`106B:0021`, UniNorth's internal PCI
//! bus, `ethernet@f`): a Sun GEM-family cell. Open Firmware 4.2.8f1's own
//! driver for it names the registers (`see txdmakick` and so on), which
//! match Linux's `sungem.h`; all are 32-bit little-endian words in BAR 0
//! (128 KB).
//!
//! - Global: `0x000C` status (the event bits 6-0 clear when read; bits
//!   31-19 the transmit completion index), `0x0010` interrupt mask (set =
//!   masked), `0x0014` acknowledge, `0x001C` status without clearing,
//!   `0x1010` software reset (bits 1-0, done at once).
//! - Transmit DMA: `0x2000` kick (the index after the last descriptor
//!   given), `0x2004` configuration (bit 0 enable, bits 4-1 the ring size,
//!   32 << n), `0x2008`/`0x200C` the ring's base, `0x2100` the completion
//!   index.
//! - Receive DMA: `0x4000` configuration (bit 0 enable, bits 4-1 the ring
//!   size, bits 12-10 the offset of the first byte in each buffer),
//!   `0x4004`/`0x4008` the base, `0x4100` kick, `0x4104` completion.
//! - MAC: `0x6030`/`0x6034` transmit and receive configuration (bit 0
//!   enable; receive bit 2 strips the FCS, bit 3 promiscuous), `0x6080`-
//!   `0x6088` the station address (each 16 bits, `0x6088` the first two
//!   bytes), status `0x6010`/`0x6014` (cleared when read).
//! - MIF: `0x620C` the MII frame register: written `01 op phy reg 1x
//!   data`, it answers with bit 16 set and the data read in bits 15-0.
//!
//! Descriptors are 16 bytes, little-endian: a control word (receive: bit
//! 31 the chip owns it, bits 30-16 the length received; transmit: bits
//! 14-0 the length, bit 31 start of frame, bit 30 end of frame), a high
//! control word (transmit bit 0: interrupt when done), the buffer's
//! address and its high half. A received frame's length includes its FCS
//! unless the receive MAC strips it (Open Firmware reads the FCS at the
//! end).
//!
//! The PHY on the MIF is a Broadcom 5201 (10/100; one of the PHYs Open
//! Firmware's driver knows), answering at every address, with the link up
//! at 100 Mb/s full duplex.

use std::collections::VecDeque;

/// Register offsets.
pub mod reg {
    pub const STATUS: u32 = 0x000C;
    pub const IMASK: u32 = 0x0010;
    pub const IACK: u32 = 0x0014;
    pub const STATUS2: u32 = 0x001C;
    pub const SWRESET: u32 = 0x1010;
    pub const TX_KICK: u32 = 0x2000;
    pub const TX_CFG: u32 = 0x2004;
    pub const TX_BASE_LO: u32 = 0x2008;
    pub const TX_DONE: u32 = 0x2100;
    pub const RX_CFG: u32 = 0x4000;
    pub const RX_BASE_LO: u32 = 0x4004;
    pub const RX_KICK: u32 = 0x4100;
    pub const RX_DONE: u32 = 0x4104;
    pub const MAC_TXRST: u32 = 0x6000;
    pub const MAC_RXRST: u32 = 0x6004;
    pub const MAC_TXSTAT: u32 = 0x6010;
    pub const MAC_RXSTAT: u32 = 0x6014;
    pub const MAC_CSTAT: u32 = 0x6018;
    pub const MAC_TXCFG: u32 = 0x6030;
    pub const MAC_RXCFG: u32 = 0x6034;
    pub const MAC_ADDR0: u32 = 0x6080;
    pub const MIF_FRAME: u32 = 0x620C;
    pub const MIF_CFG: u32 = 0x6210;
    pub const MIF_MASK: u32 = 0x6214;
    pub const MIF_STATUS: u32 = 0x6218;
}

const MIF_MDI0: u32 = 0x100;

/// Status bits (`0x000C`).
pub mod stat {
    pub const TX_INTME: u32 = 0x01;
    pub const TX_ALL: u32 = 0x02;
    pub const TX_DONE: u32 = 0x04;
    pub const RX_DONE: u32 = 0x10;
    pub const RX_NOBUF: u32 = 0x20;
    /// The MIF's polled PHY register changed (cleared by reading
    /// `MIF_STATUS`).
    pub const MIF: u32 = 0x2_0000;
    /// The bits a read of `STATUS` clears.
    pub const EVENTS: u32 = 0x7F;
}

/// The size of BAR 0.
pub const BAR_SIZE: u32 = 0x2_0000;
/// The OpenPIC source of its interrupt (the internal bus's
/// `interrupt-map`: device `0x0F` -> `0x29`).
pub const IRQ: u32 = 0x29;

const OWN: u32 = 0x8000_0000;
const TX_SOF: u32 = 0x8000_0000;
const TX_EOF: u32 = 0x4000_0000;
const RX_STRIP_FCS: u32 = 0x04;
const RX_PROMISC: u32 = 0x08;

/// The station address Open Firmware gives the chip (its `my-enet-ha`).
pub const DEFAULT_MAC: [u8; 6] = [0x00, 0x05, 0x02, 0x09, 0x08, 0x07];

/// The Broadcom 5201's registers that are not fixed.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Phy {
    bmcr: u16,
    anar: u16,
    /// The interrupt register (`0x1A`): its enable and mask bits.
    int_ctl: u16,
    /// Its status bits not yet read: bit 0 an interrupt, bit 1 the link
    /// changed.
    int_status: u16,
}

/// The Broadcom 5201's interrupt register.
const PHY_INT: u32 = 0x1A;
/// Its interrupt enable bit.
const PHY_INT_ENABLE: u16 = 0x4000;

impl Phy {
    fn read(&self, r: u32) -> u16 {
        match r {
            0 => self.bmcr,
            // 100 and 10 Mb/s, full and half duplex; autonegotiation able
            // and complete; link up; extended registers.
            1 => 0x782D,
            2 => 0x0040,
            3 => 0x6212,
            4 => self.anar,
            // The link partner: the same abilities, acknowledged.
            5 => 0x45E1,
            6 => 0x0001,
            // Auxiliary status: 100 Mb/s (bit 1), full duplex (bit 0).
            0x18 => 0x0003,
            PHY_INT => self.int_ctl | self.int_status,
            _ => 0,
        }
    }

    /// A read through the MIF's frame register: reading the interrupt
    /// register clears its status bits.
    fn mii_read(&mut self, r: u32) -> u16 {
        let v = self.read(r);
        if r == PHY_INT {
            self.int_status = 0;
        }
        v
    }

    fn write(&mut self, r: u32, v: u16) {
        match r {
            // Reset and restart-autonegotiation finish at once.
            0 => self.bmcr = v & !0x8200,
            4 => self.anar = v,
            // Enabling the interrupt reports the link (which is up) as
            // changed, as the PHY does when its link comes up.
            PHY_INT => {
                self.int_ctl = v & 0xFF00;
                if v & PHY_INT_ENABLE != 0 {
                    self.int_status = 0x0003;
                }
            }
            _ => {}
        }
    }
}

/// The controller.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Gmac {
    regs: Vec<u32>,
    /// Status event bits (`stat::*`) not yet read.
    events: u32,
    mac_txstat: u32,
    mac_rxstat: u32,
    tx_done: u32,
    rx_done: u32,
    phy: Phy,
    /// The MIF's poll: the register's last value, and its bits that
    /// changed (unmasked) since `MIF_STATUS` was read.
    mif_polled: u16,
    mif_changed: u16,
    /// A frame being gathered from transmit descriptors.
    partial: Vec<u8>,
    /// Frames from the network waiting for a receive descriptor.
    incoming: VecDeque<Vec<u8>>,
    /// Frames the Mac sent, for the network.
    sent: Vec<Vec<u8>>,
    /// RAM written by the chip (start, end), for the instruction cache.
    #[serde(skip)]
    pub wrote: Vec<(u32, u32)>,
    pub frames_sent: u64,
    pub frames_received: u64,
    pub frames_dropped: u64,
    /// Register reads and writes (diagnostics).
    pub accesses: u64,
    /// The first 512 accesses: (offset, value, write) (diagnostics).
    #[serde(skip)]
    pub log: Vec<(u32, u32, bool)>,
}

impl Default for Gmac {
    fn default() -> Self {
        Gmac::new()
    }
}

fn le(ram: &[u8], a: u32) -> u32 {
    let i = a as usize;
    ram.get(i..i + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn put_le(ram: &mut [u8], a: u32, v: u32) {
    let i = a as usize;
    if let Some(b) = ram.get_mut(i..i + 4) {
        b.copy_from_slice(&v.to_le_bytes());
    }
}

impl Gmac {
    pub fn new() -> Gmac {
        let mut g = Gmac {
            regs: vec![0; (BAR_SIZE / 4) as usize],
            events: 0,
            mac_txstat: 0,
            mac_rxstat: 0,
            tx_done: 0,
            rx_done: 0,
            phy: Phy {
                bmcr: 0x3100,
                anar: 0x01E1,
                int_ctl: 0,
                int_status: 0,
            },
            mif_polled: 0,
            mif_changed: 0,
            partial: Vec::new(),
            incoming: VecDeque::new(),
            sent: Vec::new(),
            wrote: Vec::new(),
            frames_sent: 0,
            frames_received: 0,
            frames_dropped: 0,
            accesses: 0,
            log: Vec::new(),
        };
        g.store(reg::IMASK, 0xFFFF_FFFF);
        let m = DEFAULT_MAC;
        g.store(reg::MAC_ADDR0, u32::from(u16::from_be_bytes([m[4], m[5]])));
        g.store(
            reg::MAC_ADDR0 + 4,
            u32::from(u16::from_be_bytes([m[2], m[3]])),
        );
        g.store(
            reg::MAC_ADDR0 + 8,
            u32::from(u16::from_be_bytes([m[0], m[1]])),
        );
        g
    }

    fn stored(&self, o: u32) -> u32 {
        self.regs[((o & (BAR_SIZE - 1)) / 4) as usize]
    }

    fn store(&mut self, o: u32, v: u32) {
        self.regs[((o & (BAR_SIZE - 1)) / 4) as usize] = v;
    }

    /// The station address the MAC registers hold.
    pub fn station(&self) -> [u8; 6] {
        let w = |k: u32| (self.stored(reg::MAC_ADDR0 + 4 * k) as u16).to_be_bytes();
        let (a, b, c) = (w(2), w(1), w(0));
        [a[0], a[1], b[0], b[1], c[0], c[1]]
    }

    fn ring(cfg: u32) -> u32 {
        32 << ((cfg >> 1) & 0xF).min(8)
    }

    fn base(&self, lo: u32) -> u32 {
        self.stored(lo)
    }

    /// A register read (the little-endian word at `o`, aligned).
    pub fn read(&mut self, o: u32) -> u32 {
        self.accesses += 1;
        let v = self.peek(o);
        if self.log.len() < 512 {
            self.log.push((o, v, false));
        }
        match o {
            reg::STATUS => self.events &= !stat::EVENTS,
            reg::MAC_TXSTAT => self.mac_txstat = 0,
            reg::MAC_RXSTAT => self.mac_rxstat = 0,
            reg::MIF_STATUS => {
                self.mif_changed = 0;
                self.events &= !stat::MIF;
            }
            _ => {}
        }
        v
    }

    /// A register as a read would see it, without the read's effects
    /// (status bits stay set).
    pub fn peek(&self, o: u32) -> u32 {
        match o {
            reg::STATUS | reg::STATUS2 => self.status_word(),
            reg::SWRESET | reg::MAC_TXRST | reg::MAC_RXRST | reg::MAC_CSTAT => 0,
            reg::TX_DONE => self.tx_done,
            reg::RX_DONE => self.rx_done,
            reg::MAC_TXSTAT => self.mac_txstat,
            reg::MAC_RXSTAT => self.mac_rxstat,
            reg::MIF_STATUS => u32::from(self.mif_polled) << 16 | u32::from(self.mif_changed),
            // MDI0 (bit 8, read-only): a PHY on the first MDIO port. With
            // neither MDI0 nor MDI1 the Mac OS driver takes the chip to have
            // no PHY and stops after its reset.
            reg::MIF_CFG => self.stored(o) | MIF_MDI0,
            _ => self.stored(o),
        }
    }

    fn status_word(&self) -> u32 {
        self.events | (self.tx_done & 0x1FFF) << 19
    }

    /// A register write (the little-endian word); `ram` is system memory,
    /// for the transmit ring a kick starts.
    pub fn write(&mut self, o: u32, v: u32, ram: &mut [u8]) {
        self.accesses += 1;
        if self.log.len() < 512 {
            self.log.push((o, v, true));
        }
        match o {
            reg::STATUS | reg::STATUS2 | reg::TX_DONE | reg::RX_DONE => {}
            reg::IACK => self.events &= !v,
            reg::SWRESET => {
                if v & 1 != 0 {
                    self.tx_done = 0;
                    self.partial.clear();
                }
                if v & 2 != 0 {
                    self.rx_done = 0;
                }
                self.events = 0;
            }
            reg::MIF_FRAME => {
                let (op, phy_reg) = ((v >> 28) & 3, (v >> 18) & 0x1F);
                let data = if op == 1 {
                    self.phy.write(phy_reg, v as u16);
                    v as u16
                } else {
                    self.phy.mii_read(phy_reg)
                };
                self.store(o, (v & 0xFFFF_0000) | 0x1_0000 | u32::from(data));
                self.poll_mif();
            }
            reg::TX_KICK => {
                self.store(o, v);
                self.transmit(ram);
            }
            reg::RX_KICK => {
                self.store(o, v);
                self.deliver(ram);
            }
            reg::MIF_CFG | reg::MIF_MASK => {
                self.store(o, v);
                self.poll_mif();
            }
            _ => self.store(o, v),
        }
    }

    /// The MIF's automatic poll (`MIF_CFG` bit 1): it reads the PHY
    /// register in bits 7-3 and reports bits that changed, unless
    /// `MIF_MASK` masks them, in `MIF_STATUS` and with `stat::MIF`.
    /// The Mac OS driver polls the Broadcom's interrupt register this way
    /// to learn that the link is up.
    pub fn poll_mif(&mut self) {
        let cfg = self.stored(reg::MIF_CFG);
        if cfg & 2 == 0 {
            return;
        }
        let v = self.phy.read((cfg >> 3) & 0x1F);
        let changed = (v ^ self.mif_polled) & !(self.stored(reg::MIF_MASK) as u16);
        self.mif_polled = v;
        if changed != 0 {
            self.mif_changed |= changed;
            self.events |= stat::MIF;
        }
    }

    /// The interrupt line: an event the mask lets through.
    pub fn irq(&self) -> bool {
        self.events & !self.stored(reg::IMASK) & (stat::EVENTS | stat::MIF) != 0
    }

    /// Send the descriptors from the completion index to the kick.
    fn transmit(&mut self, ram: &mut [u8]) {
        let cfg = self.stored(reg::TX_CFG);
        if cfg & 1 == 0 || self.stored(reg::MAC_TXCFG) & 1 == 0 {
            return;
        }
        let n = Self::ring(cfg);
        let base = self.base(reg::TX_BASE_LO);
        let kick = self.stored(reg::TX_KICK) % n;
        let mut guard = 0;
        while self.tx_done != kick && guard < n {
            guard += 1;
            let d = base.wrapping_add(16 * self.tx_done);
            let (ctl, hi, addr) = (le(ram, d), le(ram, d + 4), le(ram, d + 8));
            if ctl & TX_SOF != 0 {
                self.partial.clear();
            }
            let len = (ctl & 0x7FFF) as usize;
            let a = addr as usize;
            if let Some(b) = ram.get(a..a + len) {
                self.partial.extend_from_slice(b);
            }
            if ctl & TX_EOF != 0 && !self.partial.is_empty() {
                self.sent.push(std::mem::take(&mut self.partial));
                self.frames_sent += 1;
                self.mac_txstat |= 1;
                self.events |= stat::TX_DONE;
            }
            if hi & 1 != 0 {
                self.events |= stat::TX_INTME;
            }
            self.tx_done = (self.tx_done + 1) % n;
        }
        self.events |= stat::TX_ALL;
    }

    /// A frame from the network: kept for the receiver if it is on and
    /// the frame is for this station (or broadcast/multicast, or the
    /// receiver is promiscuous).
    pub fn receive(&mut self, frame: &[u8]) {
        let cfg = self.stored(reg::MAC_RXCFG);
        if cfg & 1 == 0 || frame.len() < 14 || self.incoming.len() >= 64 {
            self.frames_dropped += 1;
            return;
        }
        if !(frame[..6] == self.station() || frame[0] & 1 != 0 || cfg & RX_PROMISC != 0) {
            return;
        }
        let mut f = frame.to_vec();
        if f.len() < 60 {
            f.resize(60, 0);
        }
        if cfg & RX_STRIP_FCS == 0 {
            let fcs = crc32(&f);
            f.extend_from_slice(&fcs.to_le_bytes());
        }
        self.incoming.push_back(f);
    }

    /// Frames waiting for a receive descriptor.
    pub fn pending(&self) -> usize {
        self.incoming.len()
    }

    /// Put waiting frames into the receive ring, one a descriptor.
    pub fn deliver(&mut self, ram: &mut [u8]) {
        let cfg = self.stored(reg::RX_CFG);
        if cfg & 1 == 0 || self.incoming.is_empty() {
            return;
        }
        let n = Self::ring(cfg);
        let base = self.base(reg::RX_BASE_LO);
        let kick = self.stored(reg::RX_KICK) % n;
        let offset = (cfg >> 10) & 7;
        while let Some(f) = self.incoming.front() {
            let d = base.wrapping_add(16 * self.rx_done);
            let ctl = le(ram, d);
            if self.rx_done == kick || ctl & OWN == 0 {
                self.events |= stat::RX_NOBUF;
                return;
            }
            let at = le(ram, d + 8).wrapping_add(offset);
            let len = f.len().min(0x7FFF);
            let a = at as usize;
            if let Some(b) = ram.get_mut(a..a + len) {
                b.copy_from_slice(&f[..len]);
                self.wrote.push((at, at + len as u32));
            }
            put_le(ram, d, (len as u32) << 16);
            put_le(ram, d + 4, 0);
            self.wrote.push((d, d + 8));
            self.incoming.pop_front();
            self.frames_received += 1;
            self.mac_rxstat |= 1;
            self.events |= stat::RX_DONE;
            self.rx_done = (self.rx_done + 1) % n;
        }
    }

    /// The frames the Mac has sent since the last call.
    pub fn take_sent(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sent)
    }
}

/// The IEEE 802.3 CRC-32 of a frame (the FCS, least significant byte
/// first).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    const TX_RING: u32 = 0x1000;
    const RX_RING: u32 = 0x2000;

    fn mii(g: &mut Gmac, ram: &mut [u8], op: u32, r: u32, data: u16) -> u16 {
        let v = 0x4002_0000 | op << 28 | 1 << 23 | r << 18 | u32::from(data);
        g.write(reg::MIF_FRAME, v, ram);
        let back = g.read(reg::MIF_FRAME);
        assert!(back & 0x1_0000 != 0, "the frame is done");
        back as u16
    }

    #[test]
    fn the_phy_reports_a_broadcom_5201_with_its_link_up() {
        let (mut g, mut ram) = (Gmac::new(), vec![0u8; 64]);
        // Open Firmware's miiread: 60020000 | phy << 23 | reg << 18.
        assert_eq!(mii(&mut g, &mut ram, 2, 2, 0), 0x0040);
        assert_eq!(mii(&mut g, &mut ram, 2, 3, 0), 0x6212);
        // link? : status & 0x24 (link, autonegotiation complete).
        assert_eq!(mii(&mut g, &mut ram, 2, 1, 0) & 0x24, 0x24);
        // A reset of the PHY is over at once.
        mii(&mut g, &mut ram, 1, 0, 0x8000 | 0x1000);
        assert_eq!(mii(&mut g, &mut ram, 2, 0, 0), 0x1000);
        assert_eq!(g.station(), DEFAULT_MAC);
    }

    #[test]
    fn a_frame_goes_out_through_the_transmit_ring_and_interrupts() {
        let (mut g, mut ram) = (Gmac::new(), vec![0u8; 0x8000]);
        g.write(reg::TX_BASE_LO, TX_RING, &mut ram);
        g.write(reg::TX_CFG, 1, &mut ram); // 32 entries
        g.write(reg::MAC_TXCFG, 1, &mut ram);
        g.write(reg::IMASK, !stat::TX_ALL, &mut ram);
        // Two descriptors: 14 bytes of header, then 46 of data.
        ram[0x4000..0x400E].copy_from_slice(&[0xFF; 14]);
        ram[0x5000..0x502E].fill(0xAB);
        put_le(&mut ram, TX_RING, TX_SOF | 14);
        put_le(&mut ram, TX_RING + 8, 0x4000);
        put_le(&mut ram, TX_RING + 16, TX_EOF | 46);
        put_le(&mut ram, TX_RING + 24, 0x5000);
        g.write(reg::TX_KICK, 2, &mut ram);
        let sent = g.take_sent();
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].len(), sent[0][0], sent[0][59]), (60, 0xFF, 0xAB));
        assert_eq!(g.read(reg::TX_DONE), 2);
        assert!(g.irq());
        let s = g.read(reg::STATUS);
        assert_eq!((s & stat::TX_ALL, s >> 19), (stat::TX_ALL, 2));
        assert!(!g.irq(), "reading the status clears its events");
    }

    #[test]
    fn a_frame_comes_in_through_the_receive_ring_with_its_fcs() {
        let (mut g, mut ram) = (Gmac::new(), vec![0u8; 0x8000]);
        g.write(reg::RX_BASE_LO, RX_RING, &mut ram);
        g.write(reg::RX_CFG, 1 | 2 << 10, &mut ram); // first byte at +2
        g.write(reg::MAC_RXCFG, 1, &mut ram);
        g.write(reg::IMASK, !stat::RX_DONE, &mut ram);
        for k in 0..4u32 {
            put_le(&mut ram, RX_RING + 16 * k, OWN);
            put_le(&mut ram, RX_RING + 16 * k + 8, 0x4000 + 0x800 * k);
        }
        g.write(reg::RX_KICK, 4, &mut ram);
        // Not for us: ignored. For us: delivered, padded, with the FCS.
        let mut f = vec![0x02, 0, 0, 0, 0, 1, 0x00, 0x05, 0x02, 0, 0, 1, 0x08, 0x00];
        g.receive(&f);
        assert_eq!(g.pending(), 0);
        f[..6].copy_from_slice(&DEFAULT_MAC);
        g.receive(&f);
        g.deliver(&mut ram);
        let ctl = le(&ram, RX_RING);
        assert_eq!((ctl & OWN, ctl >> 16), (0, 64), "60 bytes and the FCS");
        assert_eq!(ram[0x4002..0x4008], DEFAULT_MAC, "at the first-byte offset");
        let mut padded = f.clone();
        padded.resize(60, 0);
        assert_eq!(
            ram[0x4002 + 60..0x4002 + 64],
            crc32(&padded).to_le_bytes(),
            "the FCS, least significant byte first"
        );
        assert_eq!((g.read(reg::RX_DONE), g.irq()), (1, true));
        // With the FCS stripped, 60 bytes.
        g.write(reg::MAC_RXCFG, 1 | RX_STRIP_FCS, &mut ram);
        g.receive(&f);
        g.deliver(&mut ram);
        assert_eq!(le(&ram, RX_RING + 16) >> 16, 60);
        // A descriptor the Mac still holds stops delivery.
        put_le(&mut ram, RX_RING + 32, 0);
        g.receive(&f);
        g.deliver(&mut ram);
        assert_eq!((g.read(reg::RX_DONE), g.pending()), (2, 1));
        assert!(g.read(reg::STATUS) & stat::RX_NOBUF != 0);
    }

    #[test]
    fn the_fcs_is_the_standard_crc32() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
