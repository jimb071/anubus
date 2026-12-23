//! Apple's "Keywest" I2C cell, as in UniNorth (`0xF800_1000`, where the
//! DIMMs' SPD EEPROMs sit) and in KeyLargo (`+0x18000`). Byte registers 16
//! bytes apart: mode (port in bits 7-4, mode in bits 3-2: 2 = standard
//! with subaddress, 3 = combined), control (bit 0 AAK, 1 XADDR, 2 STOP,
//! 3 START), status (bit 1 LASTAAK), ISR (bit 0 data, 1 address, 2 stop,
//! 3 start; a one written clears), IER, address (`addr << 1 | read`),
//! subaddress, data.
//!
//! What the boot ROM does (routine at `0xFFF86A00`): it writes the mode,
//! address and subaddress, sets XADDR and waits for ISR ADDR, checks
//! LASTAAK, and acknowledges ADDR; a read then delivers a byte (ISR DATA),
//! a write sends the byte it put in the data register first. It sets STOP
//! before acknowledging the last DATA, and the cell answers with ISR STOP.
//! So every acknowledgement of ADDR or DATA moves the transfer on: with
//! STOP set it ends, otherwise the next byte goes.

use std::collections::BTreeMap;

pub mod reg {
    pub const MODE: usize = 0;
    pub const CONTROL: usize = 1;
    pub const STATUS: usize = 2;
    pub const ISR: usize = 3;
    pub const IER: usize = 4;
    pub const ADDR: usize = 5;
    pub const SUBADDR: usize = 6;
    pub const DATA: usize = 7;
}

pub const CTL_AAK: u8 = 0x01;
pub const CTL_XADDR: u8 = 0x02;
pub const CTL_STOP: u8 = 0x04;
pub const ISR_DATA: u8 = 0x01;
pub const ISR_ADDR: u8 = 0x02;
pub const ISR_STOP: u8 = 0x04;
pub const STATUS_LASTAAK: u8 = 0x02;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum State {
    Idle,
    Read,
    Write,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Keywest {
    regs: [u8; 8],
    state: State,
    /// (port, 7-bit address) -> the device's bytes (an EEPROM).
    pub devices: BTreeMap<(u8, u8), Vec<u8>>,
    /// The device being talked to and its byte pointer.
    target: Option<(u8, u8)>,
    ptr: usize,
    /// The data register was written since the last byte went out.
    data_written: bool,
    /// AAK changed while a received byte was waiting: the read ends after
    /// that byte. The boot ROM reads one byte with AAK clear and sets it
    /// once the byte is there; Open Firmware sets AAK during the address
    /// phase, reads on, and clears it with the last byte waiting. Both
    /// then acknowledge DATA and wait for STOP.
    stop_after: bool,
    /// Transfers started: (port, address byte, subaddress).
    #[serde(skip)]
    pub log: Vec<(u8, u8, u8)>,
}

impl Keywest {
    pub fn new() -> Keywest {
        Keywest {
            regs: [0; 8],
            state: State::Idle,
            devices: BTreeMap::new(),
            target: None,
            ptr: 0,
            data_written: false,
            stop_after: false,
            log: Vec::new(),
        }
    }

    /// The register a byte offset in the cell's window selects.
    pub fn reg_of(off: u32) -> usize {
        ((off >> 4) & 7) as usize
    }

    pub fn read(&mut self, r: usize) -> u8 {
        self.regs[r & 7]
    }

    pub fn write(&mut self, r: usize, v: u8) {
        match r & 7 {
            reg::CONTROL => {
                let old = self.regs[reg::CONTROL];
                self.regs[reg::CONTROL] = v;
                if (v ^ old) & CTL_AAK != 0
                    && self.state == State::Read
                    && self.regs[reg::ISR] & ISR_DATA != 0
                {
                    self.stop_after = true;
                }
                if v & CTL_XADDR != 0 {
                    self.start();
                } else if v & CTL_STOP != 0
                    && self.regs[reg::ISR] & (ISR_ADDR | ISR_DATA) == 0
                    && self.state == State::Idle
                {
                    self.regs[reg::ISR] |= ISR_STOP;
                }
            }
            reg::ISR => {
                let acked = v & self.regs[reg::ISR];
                self.regs[reg::ISR] &= !v;
                if acked & (ISR_ADDR | ISR_DATA) != 0 {
                    self.step();
                }
            }
            reg::DATA => {
                self.regs[reg::DATA] = v;
                self.data_written = true;
            }
            reg::STATUS => {}
            other => self.regs[other] = v,
        }
    }

    fn start(&mut self) {
        let port = self.regs[reg::MODE] >> 4;
        let a = self.regs[reg::ADDR];
        let sub = self.regs[reg::SUBADDR];
        if self.log.len() < 4096 {
            self.log.push((port, a, sub));
        }
        let key = (port, a >> 1);
        let present = self.devices.contains_key(&key);
        self.target = present.then_some(key);
        // Modes 2 and 3 send the subaddress; it is the byte pointer.
        if self.regs[reg::MODE] & 0x08 != 0 {
            self.ptr = usize::from(sub);
        }
        self.state = if a & 1 != 0 {
            State::Read
        } else {
            State::Write
        };
        self.data_written = false;
        self.stop_after = false;
        let st = &mut self.regs[reg::STATUS];
        *st = if present {
            *st | STATUS_LASTAAK
        } else {
            *st & !STATUS_LASTAAK
        };
        self.regs[reg::CONTROL] &= !CTL_XADDR;
        self.regs[reg::ISR] |= ISR_ADDR;
    }

    /// An ADDR or DATA event was acknowledged: end with STOP, or move the
    /// next byte.
    fn step(&mut self) {
        // STOP requested, or nobody answered the address (the cell then
        // ends the transfer by itself).
        let stop = self.regs[reg::CONTROL] & CTL_STOP != 0 || std::mem::take(&mut self.stop_after);
        if stop || self.target.is_none() {
            self.regs[reg::CONTROL] &= !(CTL_STOP | CTL_AAK);
            self.regs[reg::ISR] |= ISR_STOP;
            self.state = State::Idle;
            return;
        }
        let key = self.target.expect("checked");
        match self.state {
            State::Read => {
                let mem = &self.devices[&key];
                let b = mem
                    .get(self.ptr % mem.len().max(1))
                    .copied()
                    .unwrap_or(0xFF);
                self.ptr += 1;
                self.regs[reg::DATA] = b;
                self.regs[reg::ISR] |= ISR_DATA;
            }
            State::Write => {
                if std::mem::take(&mut self.data_written) {
                    let b = self.regs[reg::DATA];
                    let mem = self.devices.get_mut(&key).expect("present");
                    if !mem.is_empty() {
                        let n = mem.len();
                        mem[self.ptr % n] = b;
                    }
                    self.ptr += 1;
                    self.regs[reg::ISR] |= ISR_DATA;
                }
            }
            State::Idle => {}
        }
    }
}

impl Default for Keywest {
    fn default() -> Self {
        Keywest::new()
    }
}

/// The processor card's serial EEPROM (UniNorth's I2C bus, address
/// `0x56`): the boot ROM looks for `0xC9` at `0x80` and then reads the
/// L2 cache's description: `0x9C` 1 = fitted, `0x9D` log2 of its size
/// (`0x12`-`0x15`: 256 KB to 2 MB), `0x9F` the clock ratio (high nibble
/// over low nibble), `0xA0` the SRAM type (low nibble, an index into its
/// table: 1 = pipelined burst), output hold (bits 5-4) and write-through
/// (bit 6). From these it programs `L2CR` and runs its L2 test; with no
/// EEPROM it records the L2 as failed in the `post` property of
/// `/diagnostics`, and the Mac OS then says at start-up "The built-in
/// memory test has detected a problem with cache memory."
pub fn cpu_card_eeprom() -> Vec<u8> {
    let mut e = vec![0xFF; 256];
    e[0x80] = 0xC9;
    // 1 MB of pipelined-burst L2 at half the processor clock.
    e[0x9C] = 1;
    e[0x9D] = 0x14;
    e[0x9F] = 0x21;
    e[0xA0] = 0x01;
    e
}

/// The SPD EEPROM of a PC133 SDRAM DIMM of `mb` megabytes (64-512): 64
/// bits wide, four internal banks, one or two module banks.
pub fn spd_pc133(mb: u32) -> Vec<u8> {
    // Rows, columns and module banks giving the size: 2^(r+c) * 4 banks *
    // 8 bytes per module bank.
    let (rows, cols, banks) = match mb {
        0..=64 => (12, 9, 1),
        65..=128 => (12, 10, 1),
        129..=256 => (13, 10, 1),
        _ => (13, 10, 2),
    };
    let mut spd = vec![0u8; 256];
    spd[..36].copy_from_slice(&[
        128, 8, 4, rows, cols, banks, 64, 0, 1, 0x75, 0x54, 0, 0x80, 8, 0, 1, 0x8F, 4, 6, 1, 1,
        0x0E, 0xA0, 0x60, 0, 0, 0x14, 0x0F, 0x14, 0x2D, 0x2D, 0x40, 0x15, 0x08, 0x15, 0x08,
    ]);
    // Density of one module bank: bit n = 4 MB << n.
    spd[31] = ((mb / u32::from(banks)) >> 2).trailing_zeros().min(7) as u8;
    spd[31] = 1 << spd[31];
    spd[62] = 0x12;
    spd[63] = spd[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    spd
}

/// The DIMMs for `mb` of RAM, as (SPD address, size in MB): the Sawtooth's
/// four slots (`0x50`-`0x53` on UniNorth's I2C) take PC133 DIMMs of up to
/// 512 MB, so memory over 512 MB is 512 MB DIMMs from slot 0 with any
/// remainder in the next slot (2048 MB is four of them, the board's most).
/// Sizes over 2048 MB are cut to it; a remainder that is not a size a DIMM
/// comes in (64, 128, 256 MB) is left to the next smaller one.
pub fn dimms(mb: u32) -> Vec<(u8, u32)> {
    let mut left = mb.min(2048);
    let mut out = Vec::new();
    for addr in 0x50..=0x53u8 {
        if left == 0 {
            break;
        }
        let size = if left >= 512 {
            512
        } else {
            [256, 128, 64]
                .into_iter()
                .find(|s| left >= *s)
                .unwrap_or(left)
        };
        out.push((addr, size));
        left -= size;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One byte read the way the boot ROM's routine does it.
    fn rom_read(k: &mut Keywest, addr: u8, sub: u8) -> Option<u8> {
        k.write(reg::MODE, 0x0C);
        k.write(reg::ADDR, addr << 1 | 1);
        k.write(reg::SUBADDR, sub);
        k.write(reg::CONTROL, CTL_XADDR);
        assert!(k.read(reg::ISR) & ISR_ADDR != 0);
        if k.read(reg::STATUS) & STATUS_LASTAAK == 0 {
            // The ROM only acknowledges ADDR and waits for STOP.
            k.write(reg::ISR, ISR_ADDR);
            assert!(k.read(reg::ISR) & ISR_STOP != 0);
            k.write(reg::ISR, ISR_STOP);
            return None;
        }
        k.write(reg::ISR, ISR_ADDR);
        assert!(k.read(reg::ISR) & ISR_DATA != 0);
        // The ROM sets AAK once the byte is there.
        let c = k.read(reg::CONTROL);
        k.write(reg::CONTROL, c | CTL_AAK);
        let b = k.read(reg::DATA);
        k.write(reg::ISR, ISR_DATA);
        assert!(k.read(reg::ISR) & ISR_STOP != 0);
        k.write(reg::ISR, ISR_STOP);
        assert_eq!(k.read(reg::ISR), 0);
        Some(b)
    }

    #[test]
    fn a_combined_read_returns_the_eeprom_byte_and_an_absent_device_naks() {
        let mut k = Keywest::new();
        k.devices.insert((0, 0x50), spd_pc133(256));
        assert_eq!(rom_read(&mut k, 0x50, 3), Some(13));
        assert_eq!(rom_read(&mut k, 0x50, 0), Some(128));
        assert_eq!(rom_read(&mut k, 0x51, 0), None);
    }

    #[test]
    fn open_firmware_streams_with_aak_and_clears_it_for_the_last_byte() {
        let mut k = Keywest::new();
        k.devices.insert((0, 0x50), spd_pc133(128));
        k.write(reg::MODE, 0x0C);
        k.write(reg::SUBADDR, 0);
        k.write(reg::ADDR, 0xA1);
        k.write(reg::CONTROL, CTL_XADDR);
        assert!(k.read(reg::STATUS) & STATUS_LASTAAK != 0);
        k.write(reg::CONTROL, CTL_AAK);
        k.write(reg::ISR, ISR_ADDR);
        let mut got = Vec::new();
        for i in 0..128 {
            assert_eq!(k.read(reg::ISR), ISR_DATA);
            got.push(k.read(reg::DATA));
            if i == 127 {
                k.write(reg::CONTROL, 0);
            }
            k.write(reg::ISR, ISR_DATA);
        }
        assert_eq!(k.read(reg::ISR), ISR_STOP);
        assert_eq!(got, spd_pc133(128)[..128]);
    }

    #[test]
    fn the_spd_checksum_and_size_fields_agree() {
        for mb in [64, 128, 256, 512] {
            let s = spd_pc133(mb);
            let sum = s[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b));
            assert_eq!(s[63], sum);
            let bytes = (1u64 << (s[3] + s[4])) * 4 * 8 * u64::from(s[5]);
            assert_eq!(bytes, u64::from(mb) << 20);
        }
    }

    #[test]
    fn memory_over_512_mb_is_512_mb_dimms_in_the_four_slots() {
        assert_eq!(dimms(128), [(0x50, 128)]);
        assert_eq!(dimms(512), [(0x50, 512)]);
        assert_eq!(dimms(768), [(0x50, 512), (0x51, 256)]);
        assert_eq!(dimms(1024), [(0x50, 512), (0x51, 512)]);
        assert_eq!(dimms(1536), [(0x50, 512), (0x51, 512), (0x52, 512)]);
        assert_eq!(
            dimms(2048),
            [(0x50, 512), (0x51, 512), (0x52, 512), (0x53, 512)]
        );
        for mb in [1024, 1536, 2048] {
            let total: u64 = dimms(mb)
                .iter()
                .map(|&(_, size)| {
                    let s = spd_pc133(size);
                    (1u64 << (s[3] + s[4])) * 4 * 8 * u64::from(s[5])
                })
                .sum();
            assert_eq!(total, u64::from(mb) << 20, "{mb} MB");
        }
    }
}
