//! Apple's BMAC 10 Mbit/s Ethernet controller in Heathrow (`bmac`: `reg`
//! `11000/1000`, DBDMA transmit `8200`, receive `8300`; `AAPL,interrupts`
//! 0x2A misc, 0x20 transmit DMA, 0x21 receive DMA).
//!
//! Register map (offsets from the cell, little-endian, 16 bytes apart; from
//! Linux `bmac.h`): XIFC `$000`, TXFIFOCSR `$100`, TXTH `$110`, RXFIFOCSR
//! `$120`, XCVRIF `$160` (LinkStatus `$100`), CHIPID `$170`, MIFCSR `$180`
//! (MII management: bit 0 MDC, bit 1 MDIO out, bit 2 MDIO output enable,
//! bit 3 MDIO in), SROMCSR `$190` (serial EEPROM: bit 0 chip select, bit 1
//! clock, bit 3 data in, bit 2 data out), STATUS `$200` (cleared by
//! reading; FrameReceived `$1`, FrameSent `$100`), INTDISABLE `$210` (a set
//! bit masks that status bit), TXRST `$420` (bit 0, self-clearing), TXCFG
//! `$430` (bit 0 transmit enable), RXRST `$620`, RXCFG `$630` (bit 0
//! receive enable, `$40` promiscuous, `$100` keep the CRC, `$800` hash
//! filter), MADD2/1/0 `$660`/`$670`/`$680` (station address), BHASH3-0
//! `$700`-`$730` (multicast hash).
//!
//! The station address lives in the serial EEPROM (a 93C46: `110` + six
//! address bits, then 16 data bits, most significant first) as words 10,
//! 11 and 12, each byte bit-reversed; Open Firmware reads it from there for
//! the node's `local-mac-address`, which is where the Mac OS driver takes
//! it from. The transceiver (MII, PHY address 0) reports a 10BASE-T link.
//!
//! Frames: the transmit channel's data up to the end of an OUTPUT_LAST
//! descriptor is one frame (no FCS: the chip would append it). A received
//! frame goes into one INPUT descriptor (the Mac OS driver uses a ring of
//! 1,536-byte INPUT_MORE descriptors), padded to 60 bytes, with its FCS
//! when RXCFG keeps the CRC, and followed by a two-byte receive status
//! (big-endian: the length with the FCS in bits 13-0, bit 15 = bad); the
//! descriptor ends with the residual count. The host side is
//! [`Bmac::take_sent`] / [`Bmac::receive`].

use std::collections::VecDeque;

use crate::dbdma::DmaDevice;

pub mod reg {
    pub const XCVRIF: u32 = 0x160;
    pub const CHIPID: u32 = 0x170;
    pub const MIFCSR: u32 = 0x180;
    pub const SROMCSR: u32 = 0x190;
    pub const STATUS: u32 = 0x200;
    pub const INTDISABLE: u32 = 0x210;
    pub const TXRST: u32 = 0x420;
    pub const TXCFG: u32 = 0x430;
    pub const RXRST: u32 = 0x620;
    pub const RXCFG: u32 = 0x630;
    pub const MADD2: u32 = 0x660;
    pub const MADD1: u32 = 0x670;
    pub const MADD0: u32 = 0x680;
}

/// The chip ID of the cell in Paddington, the "BMac+". The Blue and White
/// G3's Open Firmware goes by its second digit: `B` names the node
/// `compatible` "bmac", `C` "bmac+", and anything else leaves the property
/// out, with which Mac OS X finds no driver for it. (Which number a real
/// one has within `C0` to `CF` was not checked on one.)
pub const CHIPID_PADDINGTON: u32 = 0xC4;

/// The station address a new machine gets: locally administered
/// (`02:...`), so it cannot clash with a real Apple card's.
pub const DEFAULT_MAC: [u8; 6] = [0x02, 0x00, 0x47, 0x33, 0x00, 0x01];

/// STATUS bits.
pub const FRAME_RECEIVED: u32 = 0x0001;
pub const FRAME_SENT: u32 = 0x0100;

/// RXCFG bits.
pub const RX_ENABLE: u32 = 0x0001;
pub const RX_PROMISC: u32 = 0x0040;
pub const RX_KEEP_CRC: u32 = 0x0100;

/// A serial EEPROM on SROMCSR: 64 16-bit words.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Srom {
    words: Vec<u16>,
    /// Bits shifted in since chip select rose.
    count: u32,
    shift: u32,
    /// The word being read out and the bits of it already given.
    out: Option<(u16, u32)>,
    data_out: bool,
    clock: bool,
}

impl Srom {
    fn new(mac: [u8; 6]) -> Srom {
        let mut words = vec![0u16; 64];
        for i in 0..3 {
            words[10 + i] = u16::from(mac[2 * i].reverse_bits())
                | u16::from(mac[2 * i + 1].reverse_bits()) << 8;
        }
        Srom {
            words,
            count: 0,
            shift: 0,
            out: None,
            data_out: false,
            clock: false,
        }
    }

    /// SROMCSR written.
    fn write(&mut self, v: u32) {
        let (cs, clk, di) = (v & 1 != 0, v & 2 != 0, v & 8 != 0);
        if !cs {
            self.count = 0;
            self.shift = 0;
            self.out = None;
            self.data_out = false;
            self.clock = clk;
            return;
        }
        if clk && !self.clock {
            match self.out.as_mut() {
                Some((word, given)) => {
                    self.data_out = (*word << *given) & 0x8000 != 0;
                    *given += 1;
                    if *given == 16 {
                        // Sequential read: the next word follows.
                        let next = ((self.shift & 0x3F) + 1) & 0x3F;
                        self.shift = (self.shift & !0x3F) | next;
                        self.out = Some((self.words[next as usize], 0));
                    }
                }
                None => {
                    // A start bit (the first 1), then the opcode and six
                    // address bits.
                    if self.count > 0 || di {
                        self.shift = self.shift << 1 | u32::from(di);
                        self.count += 1;
                    }
                    if self.count == 9 && (self.shift >> 6) & 7 == 0b110 {
                        let addr = (self.shift & 0x3F) as usize;
                        self.out = Some((self.words[addr], 0));
                    }
                }
            }
        }
        self.clock = clk;
    }
}

/// An MII transceiver on MIFCSR (bit-banged management frames).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Mii {
    regs: [u16; 32],
    clock: bool,
    /// Bits shifted in (the frame's start, opcode, addresses).
    shift: u64,
    count: u32,
    /// A read in progress: the value and the bits given.
    out: Option<(u16, u32)>,
    write: Option<u8>,
    data_in: bool,
}

impl Mii {
    fn new() -> Mii {
        let mut regs = [0u16; 32];
        regs[0] = 0x1000; // auto-negotiation on
                          // Link up, auto-negotiation done, 10BASE-T half/full able.
        regs[1] = 0x7809 | 0x0024;
        regs[2] = 0x0040; // an identifier (Apple's OUI bits are not known)
        regs[3] = 0x6000;
        regs[4] = 0x0061; // advertises 10BASE-T, half and full duplex
        regs[5] = 0x0061; // the partner the same
        Mii {
            regs,
            clock: false,
            shift: 0,
            count: 0,
            out: None,
            write: None,
            data_in: true,
        }
    }

    fn write(&mut self, v: u32) {
        let (mdc, mdo, oe) = (v & 1 != 0, v & 2 != 0, v & 4 != 0);
        if mdc && !self.clock {
            if let Some((value, given)) = self.out.as_mut() {
                // Two turnaround bits (Z, then 0), then 16 data bits, most
                // significant first.
                self.data_in = match *given {
                    0 => true,
                    1 => false,
                    n => (*value << (n - 2)) & 0x8000 != 0,
                };
                *given += 1;
                if *given > 17 {
                    self.out = None;
                    self.count = 0;
                }
            } else if oe {
                let bit = u64::from(mdo);
                if self.count == 0 && bit == 1 {
                    // Preamble ones before the start bits.
                } else {
                    self.shift = self.shift << 1 | bit;
                    self.count += 1;
                }
                // Start (01), opcode (2), PHY (5), register (5): 14 bits.
                if self.count == 14 {
                    let f = self.shift;
                    let (op, phy, reg) = ((f >> 10) & 3, (f >> 5) & 31, (f & 31) as u8);
                    if (f >> 12) & 3 == 0b01 && op == 0b10 {
                        // A read: PHY 0 answers, others float high.
                        let v = if phy == 0 {
                            self.regs[usize::from(reg)]
                        } else {
                            0xFFFF
                        };
                        self.out = Some((v, 0));
                        self.shift = 0;
                    } else if op == 0b01 {
                        self.write = Some(reg);
                    } else {
                        self.count = 0;
                        self.shift = 0;
                    }
                }
                // A write: turnaround (2) and 16 data bits after the 14.
                if self.count == 32 {
                    if let Some(reg) = self.write.take() {
                        if reg != 1 {
                            self.regs[usize::from(reg)] = self.shift as u16;
                        }
                    }
                    self.count = 0;
                    self.shift = 0;
                }
            }
        }
        if !oe && self.out.is_none() && self.count > 0 && self.count < 14 {
            // The host let go before a whole frame: start over.
            self.count = 0;
            self.shift = 0;
        }
        self.clock = mdc;
    }
}

/// The controller.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Bmac {
    regs: Vec<u32>,
    status: u32,
    srom: Srom,
    mii: Mii,
    pub mac: [u8; 6],
    /// The frame being sent (bytes from the transmit channel).
    tx: Vec<u8>,
    /// Frames sent by the guest, for the host.
    #[serde(skip)]
    sent: VecDeque<Vec<u8>>,
    /// Frames for the guest, oldest first.
    #[serde(skip)]
    incoming: VecDeque<Vec<u8>>,
    /// The frame being received and the bytes of it given.
    rx: Option<(Vec<u8>, usize)>,
    /// The current receive descriptor has its frame.
    rx_done: bool,
    pub frames_sent: u64,
    pub frames_received: u64,
    /// Frames dropped because the receiver was off or the queue full.
    pub frames_dropped: u64,
}

impl Bmac {
    /// A controller with station address `mac`.
    pub fn new(mac: [u8; 6]) -> Bmac {
        Bmac {
            regs: vec![0; 0x100],
            status: 0,
            srom: Srom::new(mac),
            mii: Mii::new(),
            mac,
            tx: Vec::new(),
            sent: VecDeque::new(),
            incoming: VecDeque::new(),
            rx: None,
            rx_done: false,
            frames_sent: 0,
            frames_received: 0,
            frames_dropped: 0,
        }
    }

    fn reg(&self, off: u32) -> u32 {
        self.regs[(off >> 4) as usize & 0xFF]
    }

    /// The misc interrupt line: an unmasked status bit is set.
    pub fn irq(&self) -> bool {
        self.status & !self.reg(reg::INTDISABLE) != 0
    }

    /// Read a register (`off` = offset in the cell, a multiple of 16).
    pub fn read(&mut self, off: u32) -> u32 {
        match off & 0xFF0 {
            reg::STATUS => std::mem::take(&mut self.status),
            // LinkStatus (bit 8) clear: a link. The Mac OS driver polls
            // XCVRIF at open until the bit is clear and gives up ("an error
            // occurred attempting to use Ethernet") while it stays set.
            reg::XCVRIF => self.reg(reg::XCVRIF) & !0x0100,
            reg::CHIPID => 0x0001,
            reg::MIFCSR => (self.reg(reg::MIFCSR) & 7) | u32::from(self.mii.data_in) << 3,
            reg::SROMCSR => (self.reg(reg::SROMCSR) & !4) | u32::from(self.srom.data_out) << 2,
            reg::TXRST => 0,
            o => self.reg(o),
        }
    }

    /// A register's stored value, without side effects.
    pub fn peek(&self, off: u32) -> u32 {
        self.reg(off & 0xFF0)
    }

    /// Write a register.
    pub fn write(&mut self, off: u32, v: u32) {
        let o = off & 0xFF0;
        self.regs[(o >> 4) as usize] = v;
        match o {
            reg::MIFCSR => self.mii.write(v),
            reg::SROMCSR => self.srom.write(v),
            reg::TXRST => {
                self.tx.clear();
                self.regs[(reg::TXRST >> 4) as usize] = 0;
            }
            reg::RXRST => {
                self.rx = None;
                self.rx_done = false;
            }
            _ => {}
        }
    }

    /// The station address the guest programmed (MADD0-2), or the one in
    /// the EEPROM until it does.
    pub fn station(&self) -> [u8; 6] {
        let w = [
            self.reg(reg::MADD0),
            self.reg(reg::MADD1),
            self.reg(reg::MADD2),
        ];
        if w.iter().all(|w| *w == 0) {
            return self.mac;
        }
        let mut a = [0u8; 6];
        // Each register holds two address bytes, the first in the high
        // half (Linux writes `addr[0] << 8 | addr[1]` to MADD0).
        for i in 0..3 {
            a[2 * i..2 * i + 2].copy_from_slice(&(w[i] as u16).to_be_bytes());
        }
        a
    }

    /// Frames the guest sent that nobody has taken yet (diagnostics).
    pub fn sent_frames(&self) -> Vec<&[u8]> {
        self.sent.iter().map(|f| &f[..]).collect()
    }

    /// Frames the guest sent since the last call.
    pub fn take_sent(&mut self) -> Vec<Vec<u8>> {
        self.sent.drain(..).collect()
    }

    /// A frame from the network. It is kept if the receiver is on and the
    /// frame is for this station (or broadcast/multicast, or the receiver
    /// is promiscuous).
    pub fn receive(&mut self, frame: &[u8]) {
        let cfg = self.reg(reg::RXCFG);
        if cfg & RX_ENABLE == 0 || frame.len() < 14 || self.incoming.len() >= 64 {
            self.frames_dropped += 1;
            return;
        }
        let ours = frame[..6] == self.station() || frame[0] & 1 != 0 || cfg & RX_PROMISC != 0;
        if !ours {
            return;
        }
        let mut f = frame.to_vec();
        if f.len() < 60 {
            f.resize(60, 0);
        }
        if cfg & RX_KEEP_CRC != 0 {
            let fcs = crc32(&f);
            f.extend_from_slice(&fcs.to_le_bytes());
        }
        // The receive status the chip stores after the frame: a big-endian
        // halfword, the frame's length (with the FCS) in bits 13-0, bit 15
        // set for a bad frame. The Mac OS driver reads it at the end of the
        // transferred bytes and drops frames outside 64-1518 bytes or
        // marked bad (Linux skips these two bytes).
        let status = (f.len() as u16) & 0x3FFF;
        f.extend_from_slice(&status.to_be_bytes());
        self.incoming.push_back(f);
    }

    /// Frames waiting for a receive descriptor.
    pub fn pending(&self) -> usize {
        self.incoming.len() + usize::from(self.rx.is_some())
    }

    /// The device end of the transmit channel.
    pub fn tx_dma(&mut self) -> TxEnd<'_> {
        TxEnd(self)
    }

    /// The device end of the receive channel.
    pub fn rx_dma(&mut self) -> RxEnd<'_> {
        RxEnd(self)
    }
}

/// The IEEE 802.3 CRC-32 of a frame (the FCS, sent least significant byte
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

/// The transmit channel's device end.
pub struct TxEnd<'a>(&'a mut Bmac);

impl DmaDevice for TxEnd<'_> {
    fn dma_read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }
    fn dma_write(&mut self, buf: &[u8]) -> usize {
        self.0.tx.extend_from_slice(buf);
        buf.len()
    }
    fn dma_done(&self) -> bool {
        false
    }
    fn dma_terminal_count(&mut self) {
        // The end of OUTPUT_LAST: one frame.
        let b = &mut *self.0;
        let frame = std::mem::take(&mut b.tx);
        if frame.len() >= 14 {
            b.frames_sent += 1;
            if b.sent.len() < 256 {
                b.sent.push_back(frame);
            }
            b.status |= FRAME_SENT;
        }
    }
    /// Bit 5: STATUS has a frame sent. The Mac OS driver for the BMac+ has
    /// each frame's OUTPUT_LAST wait for it (wait select `00200020`).
    fn dma_status(&self) -> u8 {
        if self.0.status & FRAME_SENT != 0 {
            TX_SENT
        } else {
            0
        }
    }
    /// The LOAD_QUAD after it takes STATUS, which clears it, by the
    /// register's bus address (the cell is at `11000` of Paddington), and
    /// gives the transmit interrupt. With neither, no frame's end was ever
    /// told and the driver reset the cell about once a second.
    fn quad_read(&mut self, address: u32, _len: usize) -> Option<u32> {
        (address & 0x7_FFF0 == 0x1_1000 | reg::STATUS).then(|| self.0.read(reg::STATUS))
    }
}

/// The transmit channel's status bit for a frame sent.
const TX_SENT: u8 = 0x20;

/// The receive channel's device end.
pub struct RxEnd<'a>(&'a mut Bmac);

impl DmaDevice for RxEnd<'_> {
    fn dma_read(&mut self, buf: &mut [u8]) -> usize {
        let b = &mut *self.0;
        if b.rx_done {
            return 0;
        }
        if b.rx.is_none() {
            match b.incoming.pop_front() {
                Some(f) => b.rx = Some((f, 0)),
                None => return 0,
            }
        }
        let Some((frame, given)) = b.rx.as_mut() else {
            return 0;
        };
        let n = buf.len().min(frame.len() - *given);
        buf[..n].copy_from_slice(&frame[*given..*given + n]);
        *given += n;
        if *given == frame.len() {
            b.rx = None;
            b.rx_done = true;
            b.frames_received += 1;
            b.status |= FRAME_RECEIVED;
        }
        n
    }
    fn dma_write(&mut self, _buf: &[u8]) -> usize {
        0
    }
    fn dma_done(&self) -> bool {
        self.0.rx_done
    }
    fn dma_descriptor_done(&mut self) {
        self.0.rx_done = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 6] = [0x00, 0x05, 0x02, 0x12, 0x34, 0x56];

    /// Read EEPROM word `addr` the way Linux's `read_srom` does.
    fn srom_word(b: &mut Bmac, addr: u32) -> u16 {
        b.write(reg::SROMCSR, 0);
        let clock_in = |b: &mut Bmac, bit: u32| {
            b.write(reg::SROMCSR, bit << 3 | 1);
            b.write(reg::SROMCSR, bit << 3 | 1 | 2);
            b.write(reg::SROMCSR, bit << 3 | 1);
        };
        for bit in [1, 1, 0] {
            clock_in(b, bit);
        }
        for k in (0..6).rev() {
            clock_in(b, (addr >> k) & 1);
        }
        let mut w = 0u16;
        for _ in 0..16 {
            b.write(reg::SROMCSR, 1);
            b.write(reg::SROMCSR, 1 | 2);
            w = w << 1 | ((b.read(reg::SROMCSR) >> 2) & 1) as u16;
            b.write(reg::SROMCSR, 1);
        }
        b.write(reg::SROMCSR, 0);
        w
    }

    #[test]
    fn the_station_address_comes_out_of_the_eeprom_bit_reversed() {
        let mut b = Bmac::new(MAC);
        let mut ea = [0u8; 6];
        for i in 0..3 {
            let w = srom_word(&mut b, 10 + i as u32);
            ea[2 * i] = (w as u8).reverse_bits();
            ea[2 * i + 1] = ((w >> 8) as u8).reverse_bits();
        }
        assert_eq!(ea, MAC);
    }

    /// An MII read the way Linux's `bmac_mif_read` does it.
    fn mii_read(b: &mut Bmac, reg_no: u32) -> u16 {
        let bit = |b: &mut Bmac, v: u32| {
            let x = if v != 0 { 6 } else { 4 };
            b.write(reg::MIFCSR, x);
            b.write(reg::MIFCSR, x | 1);
        };
        b.write(reg::MIFCSR, 4);
        for _ in 0..32 {
            bit(b, 1);
        }
        for k in (0..4).rev() {
            bit(b, (6 >> k) & 1);
        }
        for k in (0..10).rev() {
            bit(b, (reg_no >> k) & 1);
        }
        b.write(reg::MIFCSR, 2);
        b.write(reg::MIFCSR, 1);
        let mut v = 0u32;
        for _ in 0..17 {
            b.write(reg::MIFCSR, 0);
            b.write(reg::MIFCSR, 1);
            v = v << 1 | (b.read(reg::MIFCSR) >> 3) & 1;
        }
        b.write(reg::MIFCSR, 4);
        v as u16
    }

    #[test]
    fn the_transceiver_reports_a_link() {
        let mut b = Bmac::new(MAC);
        assert_eq!(mii_read(&mut b, 1) & 0x0004, 0x0004, "link up");
        assert_eq!(mii_read(&mut b, 0), 0x1000);
    }

    #[test]
    fn frames_go_out_per_output_last_and_come_in_per_descriptor() {
        let mut b = Bmac::new(MAC);
        // Transmit: two pieces, then the end of the descriptor.
        let frame: Vec<u8> = (0..60u8).collect();
        let mut tx = b.tx_dma();
        tx.dma_write(&frame[..20]);
        tx.dma_write(&frame[20..]);
        tx.dma_terminal_count();
        assert_eq!(b.take_sent(), vec![frame.clone()]);
        assert_eq!(b.read(reg::STATUS) & FRAME_SENT, FRAME_SENT);
        assert_eq!(b.read(reg::STATUS), 0, "reading cleared it");
        // Receive: dropped while the receiver is off.
        b.receive(&frame);
        assert_eq!(b.frames_dropped, 1);
        b.write(reg::RXCFG, RX_ENABLE | RX_KEEP_CRC);
        let mut short = MAC.to_vec();
        short.extend_from_slice(&[1, 2, 3, 4, 5, 6, 8, 0, 0xAA]);
        b.receive(&short);
        b.receive(&[0xFF; 70]);
        // Not for this station: ignored.
        b.receive(&[0x02; 70]);
        assert_eq!(b.pending(), 2);
        let mut buf = vec![0u8; 1520];
        let mut rx = b.rx_dma();
        let n = rx.dma_read(&mut buf);
        assert_eq!(n, 66, "padded to 60, the FCS and the status");
        assert_eq!(&buf[..15], &short[..]);
        assert_eq!(
            u32::from_le_bytes(buf[60..64].try_into().unwrap()),
            crc32(&buf[..60])
        );
        assert_eq!(&buf[64..66], &[0, 64], "the status word: 64 bytes, good");
        assert!(rx.dma_done());
        assert_eq!(rx.dma_read(&mut buf), 0, "one frame per descriptor");
        rx.dma_descriptor_done();
        assert!(!rx.dma_done());
        assert_eq!(rx.dma_read(&mut buf), 76);
        assert_eq!(b.frames_received, 2);
        assert!(b.read(reg::STATUS) & FRAME_RECEIVED != 0);
    }

    /// The Mac OS driver's transmit program for the BMac+: the frame's
    /// OUTPUT_LAST waits for the "sent" status bit, then a LOAD_QUAD takes
    /// STATUS (and clears it) and interrupts.
    #[test]
    fn a_transmit_program_waits_for_the_frame_and_loads_status() {
        use crate::dbdma::{reg as ch_reg, status, Channel};
        let mut b = Bmac::new(MAC);
        let mut ch = Channel::new();
        let mut mem = vec![0u8; 0x1000];
        let mut desc = |at: usize, req: u16, command: u16, address: u32| {
            mem[at..at + 2].copy_from_slice(&req.to_le_bytes());
            mem[at + 2..at + 4].copy_from_slice(&command.to_le_bytes());
            mem[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        };
        // As the driver of Mac OS 9.2.2 writes them.
        desc(0x100, 50, 0x1002, 0x400);
        desc(0x110, 4, 0x5630, 0x8081_1200);
        desc(0x120, 0, 0x7000, 0);
        let mut tx = b.tx_dma();
        ch.write(ch_reg::WAIT_SELECT, 0x0020_0020, &mut mem, &mut tx);
        ch.write(ch_reg::COMMAND_PTR_LO, 0x100, &mut mem, &mut tx);
        ch.write(ch_reg::CONTROL, 0xD000_9000, &mut mem, &mut tx);
        ch.run(&mut mem, &mut tx);
        assert!(ch.irq, "the transmit interrupt");
        assert_eq!(ch.raw_status() & (status::ACTIVE | status::DEAD), 0);
        assert_eq!(ch.command_ptr, 0x120, "at the STOP");
        assert_eq!(b.take_sent().len(), 1);
        let loaded = u32::from_le_bytes(mem[0x118..0x11C].try_into().unwrap());
        assert_eq!(loaded, FRAME_SENT);
        assert_eq!(b.read(reg::STATUS), 0, "the load took it");
    }

    #[test]
    fn the_fcs_of_a_known_frame() {
        // CRC-32 of "123456789" is CBF43926.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
