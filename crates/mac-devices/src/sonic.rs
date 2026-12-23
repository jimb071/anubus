//! National Semiconductor DP83932 "SONIC" Ethernet controller, as on the
//! Quadra 650 and 800 (at `$5000_A000`, its 16-bit registers in the low half
//! of 32-bit slots, `4n` apart).
//!
//! The chip is a bus master: it reads its descriptors from memory and moves
//! frames between memory and the wire. Here the wire is a list of frames the
//! host takes ([`Sonic::take_sent`]) and frames the host gives
//! ([`Sonic::receive`]); the memory is anything that implements [`DmaMem`]
//! (the machine's RAM). Frames are handled at once: a transmit command sends
//! every descriptor up to the end of the list before the register write
//! returns.
//!
//! Modelled: software reset, the CAM (loaded from its descriptor area), the
//! transmit descriptor list with fragments, the receive resource area and
//! receive descriptors (with the end-of-list link re-read, the last-packet
//! flag, resource and descriptor exhaustion), address filtering (CAM,
//! broadcast, all multicast, promiscuous), loopback, and the interrupt
//! status and mask. Descriptors are read with the data-width bit of DCR: in
//! 32-bit mode a field is the low half (bytes 2-3) of a big-endian long
//! word. Not modelled: the general-purpose timer and the watchdog, the
//! tally counters' wrap interrupts, collisions and every other wire error.

/// Memory the chip reads and writes (physical addresses).
pub trait DmaMem {
    fn read8(&mut self, a: u32) -> u8;
    fn write8(&mut self, a: u32, v: u8);
}

/// Plain memory from address 0; outside it reads 0 and drops writes.
impl DmaMem for [u8] {
    fn read8(&mut self, a: u32) -> u8 {
        self.get(a as usize).copied().unwrap_or(0)
    }

    fn write8(&mut self, a: u32, v: u8) {
        if let Some(b) = self.get_mut(a as usize) {
            *b = v;
        }
    }
}

// Register numbers.
const CR: usize = 0x00;
const DCR: usize = 0x01;
const RCR: usize = 0x02;
const IMR: usize = 0x04;
const ISR: usize = 0x05;
const UTDA: usize = 0x06;
const CTDA: usize = 0x07;
const URDA: usize = 0x0D;
const CRDA: usize = 0x0E;
const CRBA0: usize = 0x0F;
const CRBA1: usize = 0x10;
const RBWC0: usize = 0x11;
const RBWC1: usize = 0x12;
const EOBC: usize = 0x13;
const URRA: usize = 0x14;
const RSA: usize = 0x15;
const REA: usize = 0x16;
const RRP: usize = 0x17;
const RWP: usize = 0x18;
const LLFA: usize = 0x1F;
const TTDA: usize = 0x20;
const CE: usize = 0x25;
const CDP: usize = 0x26;
const CDC: usize = 0x27;
const SR: usize = 0x28;
const WT0: usize = 0x29;
const WT1: usize = 0x2A;
const RSC: usize = 0x2B;
const MPT: usize = 0x2E;

// Command register bits.
pub const CR_HTX: u16 = 0x0001;
pub const CR_TXP: u16 = 0x0002;
pub const CR_RXDIS: u16 = 0x0004;
pub const CR_RXEN: u16 = 0x0008;
pub const CR_STP: u16 = 0x0010;
pub const CR_ST: u16 = 0x0020;
pub const CR_RST: u16 = 0x0080;
pub const CR_RRRA: u16 = 0x0100;
pub const CR_LCAM: u16 = 0x0200;

/// DCR: descriptors and buffers are 32 bits wide.
pub const DCR_DW: u16 = 0x0020;

// Receive control bits (the low ones are the receive status as well).
pub const RCR_PRX: u16 = 0x0001;
pub const RCR_LBK: u16 = 0x0002;
pub const RCR_LPKT: u16 = 0x0040;
pub const RCR_BC: u16 = 0x0080;
pub const RCR_MC: u16 = 0x0100;
pub const RCR_LB: u16 = 0x0600;
pub const RCR_AMC: u16 = 0x0800;
pub const RCR_PRO: u16 = 0x1000;
pub const RCR_BRD: u16 = 0x2000;

// Interrupt status bits.
pub const ISR_MP: u16 = 0x0002;
/// The general-purpose timer reached zero.
pub const ISR_TC: u16 = 0x0080;
pub const ISR_RBE: u16 = 0x0020;
pub const ISR_RDE: u16 = 0x0040;
pub const ISR_TXDN: u16 = 0x0200;
pub const ISR_PKTRX: u16 = 0x0400;
pub const ISR_PINT: u16 = 0x0800;
pub const ISR_LCD: u16 = 0x1000;

/// The end-of-list bit of a link field.
pub const EOL: u16 = 0x0001;
/// Transmit status: the packet went out.
pub const TCR_PTX: u16 = 0x0001;
/// Transmit configuration: interrupt when this descriptor is done.
pub const TX_PINT: u16 = 0x8000;

/// The silicon revision register (the DP83932C).
const REVISION: u16 = 6;

/// The general-purpose timer counts at half the 10 MHz transmit clock.
pub const TIMER_HZ: u64 = 5_000_000;

/// The shortest frame on the wire, without its check sequence.
const MIN_FRAME: usize = 60;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Sonic {
    regs: Vec<u16>,
    /// The content-addressable memory: 16 station addresses.
    cam: Vec<[u8; 6]>,
    /// The last receive descriptor's link said end of list: it is read
    /// again (at `LLFA`) when the next frame comes.
    rx_eol: bool,
    /// Timer ticks owed from the caller's clock, scaled to `TIMER_HZ`.
    #[serde(default)]
    timer_frac: u64,
    /// Frames transmitted, for the host to take.
    #[serde(skip)]
    sent: Vec<Vec<u8>>,
    /// Frames sent and received, and received frames dropped (no
    /// descriptor or buffer, or not for this station).
    pub frames_out: u64,
    pub frames_in: u64,
    pub dropped: u64,
}

impl Default for Sonic {
    fn default() -> Self {
        Sonic::new()
    }
}

impl Sonic {
    pub fn new() -> Sonic {
        let mut s = Sonic {
            regs: vec![0; 0x40],
            cam: vec![[0; 6]; 16],
            rx_eol: false,
            timer_frac: 0,
            sent: Vec::new(),
            frames_out: 0,
            frames_in: 0,
            dropped: 0,
        };
        s.hardware_reset();
        s
    }

    /// The reset pin: the chip stops in its software-reset state.
    pub fn hardware_reset(&mut self) {
        self.regs.iter_mut().for_each(|r| *r = 0);
        self.regs[CR] = CR_RST | CR_STP | CR_RXDIS;
        self.regs[SR] = REVISION;
        self.rx_eol = false;
    }

    /// The interrupt output: an unmasked status bit.
    pub fn irq(&self) -> bool {
        self.regs[ISR] & self.regs[IMR] != 0
    }

    pub fn reg(&self, n: usize) -> u16 {
        self.regs[n & 0x3F]
    }

    /// The CAM's entries the CAM enable register switches on.
    pub fn stations(&self) -> Vec<[u8; 6]> {
        (0..16)
            .filter(|i| self.regs[CE] & (1 << i) != 0)
            .map(|i| self.cam[i])
            .collect()
    }

    /// Frames sent since the last call.
    pub fn take_sent(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sent)
    }

    fn in_reset(&self) -> bool {
        self.regs[CR] & CR_RST != 0
    }

    /// A byte at offset `off` of the register window (`$100` bytes: register
    /// `n` in the low half of the long word at `4n`).
    pub fn read8(&self, off: u32) -> u8 {
        let r = self.regs[((off >> 2) & 0x3F) as usize];
        match off & 3 {
            2 => (r >> 8) as u8,
            3 => r as u8,
            _ => 0,
        }
    }

    /// Write a byte of the register window; a command takes effect at once.
    pub fn write8(&mut self, off: u32, v: u8, mem: &mut (impl DmaMem + ?Sized)) {
        let n = ((off >> 2) & 0x3F) as usize;
        let (value, mask) = match off & 3 {
            2 => (u16::from(v) << 8, 0xFF00),
            3 => (u16::from(v), 0x00FF),
            _ => return,
        };
        self.write(n, value, mask, mem);
    }

    /// Write the bits `mask` of register `n`.
    pub fn write(&mut self, n: usize, value: u16, mask: u16, mem: &mut (impl DmaMem + ?Sized)) {
        let v = value & mask;
        match n {
            CR => self.command(v, mask, mem),
            // Writing ones clears status bits.
            ISR => self.regs[ISR] &= !v,
            SR => {}
            _ => {
                let r = &mut self.regs[n & 0x3F];
                *r = (*r & !mask) | v;
            }
        }
    }

    /// Runs the general-purpose timer for `ticks` of a clock at `hz`. While
    /// CR ST is set the count in WT1:WT0 goes down; at zero the chip sets
    /// ISR TC and stops the timer (CR STP). The Mac driver times its
    /// self-tests with it.
    pub fn advance(&mut self, ticks: u32, hz: u64) {
        if self.regs[CR] & CR_ST == 0 || self.in_reset() {
            self.timer_frac = 0;
            return;
        }
        self.timer_frac += u64::from(ticks) * TIMER_HZ;
        let n = self.timer_frac / hz;
        self.timer_frac %= hz;
        if n == 0 {
            return;
        }
        let count = u64::from(self.regs[WT1]) << 16 | u64::from(self.regs[WT0]);
        if n >= count {
            self.regs[WT0] = 0;
            self.regs[WT1] = 0;
            self.regs[ISR] |= ISR_TC;
            self.regs[CR] = (self.regs[CR] & !CR_ST) | CR_STP;
        } else {
            let left = count - n;
            self.regs[WT0] = left as u16;
            self.regs[WT1] = (left >> 16) as u16;
        }
    }

    fn command(&mut self, v: u16, mask: u16, mem: &mut (impl DmaMem + ?Sized)) {
        if mask & 0x00FF != 0 {
            if v & CR_RST != 0 {
                self.regs[CR] |= CR_RST;
                self.regs[CR] &= !(CR_TXP | CR_RXEN);
                self.regs[CR] |= CR_RXDIS;
                return;
            }
            // Writing the low byte without RST takes the chip out of reset.
            self.regs[CR] &= !CR_RST;
            if v & CR_RXDIS != 0 {
                self.regs[CR] = (self.regs[CR] & !CR_RXEN) | CR_RXDIS;
            } else if v & CR_RXEN != 0 {
                self.regs[CR] = (self.regs[CR] & !CR_RXDIS) | CR_RXEN;
            }
            if v & CR_STP != 0 {
                self.regs[CR] = (self.regs[CR] & !CR_ST) | CR_STP;
            } else if v & CR_ST != 0 {
                self.regs[CR] = (self.regs[CR] & !CR_STP) | CR_ST;
            }
            // HTX reads back set until the next TXP (the Mac driver's stop
            // routine waits for CR to read ST | RXDIS | HTX).
            if v & CR_HTX != 0 {
                self.regs[CR] = (self.regs[CR] & !CR_TXP) | CR_HTX;
            } else if v & CR_TXP != 0 {
                self.regs[CR] &= !CR_HTX;
                self.transmit(mem);
            }
        }
        if mask & 0xFF00 != 0 && !self.in_reset() {
            if v & CR_RRRA != 0 {
                self.read_rra(mem);
            }
            if v & CR_LCAM != 0 {
                self.load_cam(mem);
            }
        }
    }

    /// Bytes a descriptor field takes: 4 in 32-bit mode, 2 in 16-bit mode.
    fn field_size(&self) -> u32 {
        if self.regs[DCR] & DCR_DW != 0 {
            4
        } else {
            2
        }
    }

    /// Field `i` of the descriptor at `base`.
    fn field(&self, mem: &mut (impl DmaMem + ?Sized), base: u32, i: u32) -> u16 {
        let w = self.field_size();
        let a = base.wrapping_add(i * w).wrapping_add(w - 2);
        u16::from_be_bytes([mem.read8(a), mem.read8(a.wrapping_add(1))])
    }

    fn set_field(&self, mem: &mut (impl DmaMem + ?Sized), base: u32, i: u32, v: u16) {
        let w = self.field_size();
        let a = base.wrapping_add(i * w).wrapping_add(w - 2);
        let [hi, lo] = v.to_be_bytes();
        mem.write8(a, hi);
        mem.write8(a.wrapping_add(1), lo);
        if w == 4 {
            mem.write8(base.wrapping_add(i * w), 0);
            mem.write8(base.wrapping_add(i * w + 1), 0);
        }
    }

    fn upper(&self, n: usize) -> u32 {
        u32::from(self.regs[n]) << 16
    }

    /// Load the CAM: `CDC` descriptors from `URRA:CDP` (entry pointer and the
    /// address's three 16-bit ports, low byte first), then the enable word.
    fn load_cam(&mut self, mem: &mut (impl DmaMem + ?Sized)) {
        let base = self.upper(URRA);
        let w = self.field_size();
        let mut at = base | u32::from(self.regs[CDP]);
        for _ in 0..(self.regs[CDC] & 0x1F) {
            let entry = usize::from(self.field(mem, at, 0) & 0xF);
            let mut addr = [0u8; 6];
            for p in 0..3 {
                let port = self.field(mem, at, 1 + p as u32);
                addr[2 * p] = port as u8;
                addr[2 * p + 1] = (port >> 8) as u8;
            }
            self.cam[entry] = addr;
            at = at.wrapping_add(4 * w);
        }
        self.regs[CE] = self.field(mem, at, 0);
        self.regs[CDP] = at as u16;
        self.regs[CDC] = 0;
        self.regs[CR] &= !CR_LCAM;
        self.regs[ISR] |= ISR_LCD;
    }

    /// Take the next receive buffer from the resource area: false when the
    /// read pointer has caught up with the write pointer.
    fn read_rra(&mut self, mem: &mut (impl DmaMem + ?Sized)) -> bool {
        if self.regs[RRP] == self.regs[RWP] {
            self.regs[ISR] |= ISR_RBE;
            return false;
        }
        let w = self.field_size();
        let at = self.upper(URRA) | u32::from(self.regs[RRP]);
        self.regs[CRBA0] = self.field(mem, at, 0);
        self.regs[CRBA1] = self.field(mem, at, 1);
        self.regs[RBWC0] = self.field(mem, at, 2);
        self.regs[RBWC1] = self.field(mem, at, 3);
        let mut next = self.regs[RRP].wrapping_add((4 * w) as u16);
        if next >= self.regs[REA] {
            next = self.regs[RSA];
        }
        self.regs[RRP] = next;
        // The resource sequence number (high byte of RSC) moves on; the
        // packet sequence number starts again.
        self.regs[RSC] = (self.regs[RSC] & 0xFF00).wrapping_add(0x0100);
        self.regs[CR] &= !CR_RRRA;
        true
    }

    /// Send every descriptor from `UTDA:CTDA` to the one whose link says end
    /// of list.
    fn transmit(&mut self, mem: &mut (impl DmaMem + ?Sized)) {
        self.regs[CR] |= CR_TXP;
        for _ in 0..1024 {
            let base = self.upper(UTDA) | u32::from(self.regs[CTDA]);
            self.regs[TTDA] = self.regs[CTDA];
            let config = self.field(mem, base, 1);
            let frags = u32::from(self.field(mem, base, 3)).min(64);
            let mut frame = Vec::new();
            for f in 0..frags {
                let lo = u32::from(self.field(mem, base, 4 + 3 * f));
                let hi = u32::from(self.field(mem, base, 5 + 3 * f));
                let size = self.field(mem, base, 6 + 3 * f);
                let at = hi << 16 | lo;
                for i in 0..u32::from(size) {
                    if frame.len() >= 1518 {
                        break;
                    }
                    frame.push(mem.read8(at.wrapping_add(i)));
                }
            }
            self.set_field(mem, base, 0, TCR_PTX);
            if frame.len() >= 14 {
                if frame.len() < MIN_FRAME {
                    frame.resize(MIN_FRAME, 0);
                }
                self.frames_out += 1;
                if self.regs[RCR] & RCR_LB != 0 {
                    // Loopback: the frame comes straight back in.
                    self.receive(&frame, mem);
                } else {
                    self.sent.push(frame);
                }
            }
            if config & TX_PINT != 0 {
                self.regs[ISR] |= ISR_PINT;
            }
            let link = self.field(mem, base, 4 + 3 * frags);
            if link & EOL != 0 {
                break;
            }
            self.regs[CTDA] = link;
        }
        self.regs[CR] &= !CR_TXP;
        self.regs[ISR] |= ISR_TXDN;
    }

    /// Whether the chip takes a frame for this destination.
    fn accepts(&self, dest: &[u8]) -> bool {
        let rcr = self.regs[RCR];
        if rcr & RCR_PRO != 0 {
            return true;
        }
        if dest.iter().all(|&b| b == 0xFF) {
            return rcr & RCR_BRD != 0;
        }
        if dest[0] & 1 != 0 && rcr & RCR_AMC != 0 {
            return true;
        }
        self.stations().iter().any(|s| s[..] == dest[..6])
    }

    /// A frame from the wire (without its check sequence). Returns whether
    /// it was stored in a receive buffer.
    pub fn receive(&mut self, frame: &[u8], mem: &mut (impl DmaMem + ?Sized)) -> bool {
        if self.in_reset() || self.regs[CR] & CR_RXEN == 0 || frame.len() < 14 {
            return false;
        }
        if !self.accepts(&frame[..6]) {
            return false;
        }
        let mut data = frame.to_vec();
        if data.len() < MIN_FRAME {
            data.resize(MIN_FRAME, 0);
        }
        data.extend_from_slice(&crc32(&data).to_le_bytes());
        // A descriptor: after an end of list, the last link is read again.
        if self.rx_eol {
            let llfa = self.upper(URDA) | u32::from(self.regs[LLFA]);
            let link = {
                let w = self.field_size();
                let a = llfa.wrapping_add(w - 2);
                u16::from_be_bytes([mem.read8(a), mem.read8(a.wrapping_add(1))])
            };
            if link & EOL != 0 {
                return self.drop_frame(ISR_RDE);
            }
            self.regs[CRDA] = link;
            self.rx_eol = false;
        }
        let rd = self.upper(URDA) | u32::from(self.regs[CRDA]);
        if self.field(mem, rd, 6) == 0 {
            return self.drop_frame(ISR_RDE);
        }
        // A buffer: the current one if it has room for the frame.
        let words = |s: &Sonic| u32::from(s.regs[RBWC1]) << 16 | u32::from(s.regs[RBWC0]);
        if words(self) * 2 < data.len() as u32 && !self.read_rra(mem) {
            return self.drop_frame(0);
        }
        if words(self) * 2 < data.len() as u32 {
            return self.drop_frame(ISR_RBE);
        }
        let at = u32::from(self.regs[CRBA1]) << 16 | u32::from(self.regs[CRBA0]);
        for (i, &b) in data.iter().enumerate() {
            mem.write8(at.wrapping_add(i as u32), b);
        }
        // The next frame starts on a word boundary of the bus.
        let step = (data.len() as u32).next_multiple_of(self.field_size());
        let next = at.wrapping_add(step);
        let left = words(self).saturating_sub(step / 2);
        self.regs[CRBA0] = next as u16;
        self.regs[CRBA1] = (next >> 16) as u16;
        self.regs[RBWC0] = left as u16;
        self.regs[RBWC1] = (left >> 16) as u16;
        let mut status = RCR_PRX;
        if frame[..6].iter().all(|&b| b == 0xFF) {
            status |= RCR_BC;
        } else if frame[0] & 1 != 0 {
            status |= RCR_MC;
        }
        if self.regs[RCR] & RCR_LB != 0 {
            status |= RCR_LBK;
        }
        // The buffer is used up when what is left is below the end-of-buffer
        // count: this is its last packet, and the next buffer is taken.
        if left < u32::from(self.regs[EOBC]) {
            status |= RCR_LPKT;
        }
        self.set_field(mem, rd, 0, status);
        self.set_field(mem, rd, 1, data.len() as u16);
        self.set_field(mem, rd, 2, at as u16);
        self.set_field(mem, rd, 3, (at >> 16) as u16);
        self.set_field(mem, rd, 4, self.regs[RSC]);
        self.set_field(mem, rd, 6, 0);
        self.regs[RSC] = (self.regs[RSC] & 0xFF00) | (self.regs[RSC].wrapping_add(1) & 0xFF);
        if status & RCR_LPKT != 0 {
            self.read_rra(mem);
        }
        let link = self.field(mem, rd, 5);
        if link & EOL != 0 {
            self.regs[LLFA] = (rd.wrapping_add(5 * self.field_size())) as u16;
            self.rx_eol = true;
        } else {
            self.regs[CRDA] = link;
        }
        self.frames_in += 1;
        self.regs[ISR] |= ISR_PKTRX;
        true
    }

    fn drop_frame(&mut self, status: u16) -> bool {
        self.regs[ISR] |= status | ISR_MP;
        self.regs[MPT] = self.regs[MPT].wrapping_add(1);
        self.dropped += 1;
        false
    }
}

/// The Ethernet frame check sequence (CRC-32, sent low byte first).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATION: [u8; 6] = [0x08, 0x00, 0x07, 0x12, 0x34, 0x56];

    /// A long-word field of a 32-bit descriptor.
    fn put(mem: &mut [u8], at: u32, i: u32, v: u16) {
        let a = (at + 4 * i) as usize;
        mem[a..a + 4].copy_from_slice(&u32::from(v).to_be_bytes());
    }

    fn get(mem: &[u8], at: u32, i: u32) -> u16 {
        let a = (at + 4 * i) as usize;
        u16::from_be_bytes([mem[a + 2], mem[a + 3]])
    }

    /// A chip out of reset in 32-bit mode with the station address in CAM
    /// entry 0 and broadcasts accepted.
    fn ready(mem: &mut [u8]) -> Sonic {
        let mut s = Sonic::new();
        s.write(DCR, DCR_DW, 0xFFFF, mem);
        s.write(RCR, RCR_BRD, 0xFFFF, mem);
        s.write(IMR, 0x7FFF, 0xFFFF, mem);
        s.write(URRA, 0, 0xFFFF, mem);
        // CAM descriptor at $100: entry 0, the address, then CE = 1.
        put(mem, 0x100, 0, 0);
        for p in 0..3 {
            put(
                mem,
                0x100,
                1 + p,
                u16::from(STATION[2 * p as usize + 1]) << 8 | u16::from(STATION[2 * p as usize]),
            );
        }
        put(mem, 0x110, 0, 1);
        s.write(CDP, 0x100, 0xFFFF, mem);
        s.write(CDC, 1, 0xFFFF, mem);
        s.write(CR, 0, 0xFFFF, mem);
        s.write(CR, CR_LCAM, 0xFFFF, mem);
        s
    }

    #[test]
    fn reset_state_and_registers_by_byte_lane() {
        let mut mem = vec![0u8; 0x1000];
        let mut s = Sonic::new();
        assert_eq!(s.reg(CR), CR_RST | CR_STP | CR_RXDIS);
        assert_eq!(s.read8(4 * SR as u32 + 3), REVISION as u8);
        // Register n in the low half of the long word at 4n.
        s.write8(4 * IMR as u32 + 2, 0x12, mem.as_mut_slice());
        s.write8(4 * IMR as u32 + 3, 0x34, mem.as_mut_slice());
        s.write8(4 * IMR as u32, 0xFF, mem.as_mut_slice());
        assert_eq!(s.reg(IMR), 0x1234);
        assert_eq!(s.read8(4 * IMR as u32 + 2), 0x12);
        assert_eq!(s.read8(4 * IMR as u32), 0);
    }

    #[test]
    fn the_cam_loads_from_its_descriptors_and_filters_frames() {
        let mut mem = vec![0u8; 0x1000];
        let s = ready(&mut mem);
        assert_eq!(s.stations(), vec![STATION]);
        assert_ne!(s.reg(ISR) & ISR_LCD, 0, "load CAM done");
        assert_eq!(s.reg(CR) & CR_LCAM, 0);
        assert!(s.accepts(&STATION));
        assert!(s.accepts(&[0xFF; 6]));
        assert!(!s.accepts(&[0x08, 0x00, 0x07, 0x99, 0x99, 0x99]));
        assert!(
            !s.accepts(&[0x09, 0x00, 0x07, 0xFF, 0xFF, 0xFF]),
            "multicast"
        );
    }

    #[test]
    fn a_transmit_list_sends_each_descriptor_s_fragments() {
        let mut mem = vec![0u8; 0x4000];
        let mut s = ready(&mut mem);
        // Two descriptors at $200 and $280: the first of two fragments, the
        // second of one, its link the end of the list.
        let header: Vec<u8> = [[0xFF; 6], STATION].concat();
        mem[0x1000..0x100C].copy_from_slice(&header);
        mem[0x1100..0x1102].copy_from_slice(&[0x08, 0x06]);
        mem[0x1200..0x1240].iter_mut().for_each(|b| *b = 0xAB);
        put(&mut mem, 0x200, 1, TX_PINT);
        put(&mut mem, 0x200, 3, 2);
        put(&mut mem, 0x200, 4, 0x1000);
        put(&mut mem, 0x200, 6, 12);
        put(&mut mem, 0x200, 7, 0x1100);
        put(&mut mem, 0x200, 9, 2);
        put(&mut mem, 0x200, 10, 0x280);
        put(&mut mem, 0x280, 3, 1);
        put(&mut mem, 0x280, 4, 0x1200);
        put(&mut mem, 0x280, 6, 0x40);
        put(&mut mem, 0x280, 7, EOL);
        s.write(UTDA, 0, 0xFFFF, &mut mem[..]);
        s.write(CTDA, 0x200, 0xFFFF, &mut mem[..]);
        s.write(CR, CR_TXP, 0x00FF, &mut mem[..]);
        let sent = s.take_sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(&sent[0][..12], &header[..]);
        assert_eq!(&sent[0][12..14], &[0x08, 0x06]);
        assert_eq!(sent[0].len(), MIN_FRAME, "padded to the shortest frame");
        assert_eq!(sent[1], vec![0xAB; 0x40]);
        assert_eq!(get(&mem, 0x200, 0), TCR_PTX);
        assert_eq!(get(&mem, 0x280, 0), TCR_PTX);
        assert_eq!(s.reg(CTDA), 0x280, "stays at the last descriptor");
        assert_eq!(s.reg(CR) & CR_TXP, 0);
        assert_eq!(s.reg(ISR) & (ISR_TXDN | ISR_PINT), ISR_TXDN | ISR_PINT);
        assert!(s.irq());
    }

    /// A receive area at $400 (three entries, two of them handed over:
    /// buffers of $100 words at $2000 and $2400) and three descriptors at
    /// $800, the last one ending the list.
    fn receive_setup(mem: &mut [u8], s: &mut Sonic) {
        for (i, buf) in [0x2000u16, 0x2400, 0x2800].into_iter().enumerate() {
            let at = 0x400 + 16 * i as u32;
            put(mem, at, 0, buf);
            put(mem, at, 2, 0x100);
        }
        for i in 0..3u32 {
            let at = 0x800 + 0x1C * i;
            put(mem, at, 6, 1);
            put(mem, at, 5, if i == 2 { EOL } else { (at + 0x1C) as u16 });
        }
        s.write(RSA, 0x400, 0xFFFF, mem);
        s.write(REA, 0x430, 0xFFFF, mem);
        s.write(RRP, 0x400, 0xFFFF, mem);
        s.write(RWP, 0x420, 0xFFFF, mem);
        s.write(EOBC, 0x100 - 0x30, 0xFFFF, mem);
        s.write(URDA, 0, 0xFFFF, mem);
        s.write(CRDA, 0x800, 0xFFFF, mem);
        s.write(CR, CR_RRRA, 0xFF00, mem);
        s.write(CR, CR_RXEN, 0x00FF, mem);
    }

    #[test]
    fn received_frames_fill_buffers_and_descriptors_until_the_list_ends() {
        let mut mem = vec![0u8; 0x4000];
        let mut s = ready(&mut mem);
        receive_setup(&mut mem, &mut s);
        assert_eq!(s.reg(CRBA0), 0x2000);
        assert_eq!(s.reg(RRP), 0x410);
        let frame: Vec<u8> = [STATION.to_vec(), vec![1; 6], vec![0x08, 0x00], vec![7; 46]].concat();
        assert!(s.receive(&frame, &mut mem[..]));
        // Descriptor 0: received, 64 bytes with the check sequence, at the
        // buffer's start.
        assert_eq!(get(&mem, 0x800, 0) & RCR_PRX, RCR_PRX);
        assert_eq!(get(&mem, 0x800, 1), 64);
        assert_eq!(get(&mem, 0x800, 2), 0x2000);
        assert_eq!(get(&mem, 0x800, 6), 0, "in use by the host now");
        assert_eq!(&mem[0x2000..0x2000 + frame.len()], &frame[..]);
        let fcs = crc32(&mem[0x2000..0x2000 + 60]);
        assert_eq!(&mem[0x203C..0x2040], &fcs.to_le_bytes());
        assert_eq!(s.reg(CRDA), 0x81C);
        assert_ne!(s.reg(ISR) & ISR_PKTRX, 0);
        // A frame for another station is not taken.
        let mut other = frame.clone();
        other[5] ^= 1;
        assert!(!s.receive(&other, &mut mem[..]));
        // A broadcast: the second descriptor; the buffer is below its
        // end-of-buffer count after it, so this is its last packet and the
        // next buffer is taken.
        let bcast: Vec<u8> = [vec![0xFF; 6], frame[6..].to_vec()].concat();
        assert!(s.receive(&bcast, &mut mem[..]));
        assert_eq!(get(&mem, 0x81C, 2), 0x2040);
        let st = get(&mem, 0x81C, 0);
        assert_eq!(st & (RCR_BC | RCR_LPKT), RCR_BC | RCR_LPKT);
        assert_eq!(s.reg(CRBA0), 0x2400);
        // The third descriptor ends the list: after it the chip waits.
        assert!(s.receive(&frame, &mut mem[..]));
        assert!(!s.receive(&frame, &mut mem[..]));
        assert_ne!(s.reg(ISR) & ISR_RDE, 0);
        // The host hands the first descriptor back and links it in: the
        // next frame goes there.
        put(&mut mem, 0x800, 6, 1);
        put(&mut mem, 0x800, 5, EOL);
        put(&mut mem, 0x838, 5, 0x800);
        assert!(s.receive(&frame, &mut mem[..]));
        assert_eq!(get(&mem, 0x800, 6), 0);
        assert_eq!(s.dropped, 1, "only the one with no descriptor");
    }

    #[test]
    fn loopback_brings_a_sent_frame_back_in() {
        let mut mem = vec![0u8; 0x4000];
        let mut s = ready(&mut mem);
        receive_setup(&mut mem, &mut s);
        s.write(RCR, RCR_BRD | 0x0200, 0xFFFF, &mut mem[..]);
        mem[0x1000..0x1006].copy_from_slice(&STATION);
        put(&mut mem, 0x200, 3, 1);
        put(&mut mem, 0x200, 4, 0x1000);
        put(&mut mem, 0x200, 6, 60);
        put(&mut mem, 0x200, 7, EOL);
        s.write(CTDA, 0x200, 0xFFFF, &mut mem[..]);
        s.write(CR, CR_TXP, 0x00FF, &mut mem[..]);
        assert!(s.take_sent().is_empty(), "nothing on the wire");
        assert_eq!(get(&mem, 0x800, 0) & (RCR_PRX | RCR_LBK), RCR_PRX | RCR_LBK);
        assert_eq!(&mem[0x2000..0x2006], &STATION);
    }

    #[test]
    fn the_check_sequence_is_the_ethernet_crc() {
        // The standard check value of CRC-32.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
    #[test]
    fn the_timer_counts_down_and_raises_tc() {
        let mut s = Sonic::new();
        let mut mem = vec![0u8; 0x100];
        s.write(CR, 0, 0x00FF, &mut mem[..]);
        s.write(WT0, 10, 0xFFFF, &mut mem[..]);
        s.write(WT1, 0, 0xFFFF, &mut mem[..]);
        // Stopped, the count stays.
        s.advance(100, TIMER_HZ);
        assert_eq!(s.reg(WT0), 10);
        s.write(CR, CR_ST, 0x00FF, &mut mem[..]);
        s.advance(4, TIMER_HZ);
        assert_eq!(s.reg(WT0), 6);
        assert_eq!(s.reg(ISR) & ISR_TC, 0);
        s.advance(6, TIMER_HZ);
        assert_ne!(s.reg(ISR) & ISR_TC, 0);
        assert_eq!(s.reg(CR) & (CR_ST | CR_STP), CR_STP);
    }
}
