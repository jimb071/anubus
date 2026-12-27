//! Apple 343-0042 real-time clock / PRAM chip, driven over three VIA lines
//! (enable, clock, data) with a bit-serial protocol.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum State {
    Command,
    /// Waiting for the second byte of an extended (PRAM > 0x1F) command.
    ExtAddr,
    ReadData,
    WriteData,
    Idle,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Rtc {
    pub seconds: u32,
    #[serde(with = "pram_bytes")]
    pub pram: [u8; 256],
    write_protect: bool,
    state: State,
    shift: u8,
    bits: u8,
    cmd: u8,
    addr: u8,
    reading: bool,
    out: u8,
    out_idx: u8,
    clk: bool,
    enabled: bool,
    /// A start-up disk chosen outside the Mac (the profile's
    /// `startup_scsi_id`): the `DefaultStartup` record put at extended PRAM
    /// `$78`-`$7B` when the ROM reads `$78` (`_GetDefaultStartup`), at each
    /// read until one is made with the extended PRAM signed
    /// ([`PRAM_SIGNATURES`]): a ROM that finds its PRAM blank reads the
    /// record, writes its defaults over it, and reads it again. After that
    /// read, a choice made in the Startup Disk control panel stands until
    /// the next power-on.
    #[serde(skip)]
    pub startup_record: Option<[u8; 4]>,
}

impl Default for Rtc {
    fn default() -> Self {
        Rtc {
            seconds: 0,
            pram: [0; 256],
            write_protect: true,
            state: State::Idle,
            shift: 0,
            bits: 0,
            cmd: 0,
            addr: 0,
            reading: false,
            out: 0,
            out_idx: 0,
            clk: false,
            enabled: false,
            startup_record: None,
        }
    }
}

/// The classic 20-byte parameter RAM of an initialised Classic/SE (captured
/// from a boot), in the order of the traditional PRAM addresses `$00`-`$13`.
/// `$A8` as its first byte is what marks it valid ([`pram_is_valid`]); a ROM
/// that finds anything else initialises its own defaults and ignores the
/// stored settings.
///
/// In the chip's 256 bytes (the extended PRAM, which is how [`Rtc::pram`] is
/// indexed) the traditional addresses `$00`-`$0F` are bytes `$10`-`$1F` and
/// `$10`-`$13` are bytes `$08`-`$0B`: see [`classic_index`].
pub const DEFAULT_PRAM: [u8; 20] = [
    0xA8, 0x00, 0x01, 0x00, 0xCC, 0x0A, 0xCC, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x63, 0x00,
    0x03, 0x88, 0x00, 0x6C,
];

/// Extended PRAM address of `DefaultStartup` (`_GetDefaultStartup`): the
/// drive number (`$FFFF` for any drive) and the driver's reference number,
/// two words (`$FFDF` - ID for a SCSI disk).
pub const STARTUP_RECORD: u8 = 0x78;

/// The `DefaultStartup` record that starts from the disk at SCSI `id` on any
/// drive number (what the 68k Macs' Startup Disk control panel writes).
pub const fn startup_record_for_scsi(id: u8) -> [u8; 4] {
    let r = 0xFFDFu16 - id as u16;
    [0xFF, 0xFF, (r >> 8) as u8, r as u8]
}

/// The record as the Macs with SCSI Manager 4.3 in ROM have it (the Power
/// Macintosh 6100 to 8500; the Beige G3 too): the disk at SCSI `id` on
/// `bus`, 0 for the internal one.
pub const fn startup_record_for_scsi_bus(bus: u8, id: u8) -> [u8; 4] {
    [id << 3, 1, 0, bus]
}

/// Index of the validity byte (`SPValid`, traditional PRAM address 0).
pub const SP_VALID: usize = 0x10;

/// Where the extended-PRAM signature `NuMc` lives. The Macintosh II family
/// and the Quadras wipe all 256 bytes to their defaults when it is missing.
pub const XPRAM_SIG: std::ops::Range<usize> = 0x0C..0x10;

/// The signatures the ROMs write there: the Macintosh II family's and the
/// Quadras' `NuMc`, the SE's and Classic's `Bugs`.
pub const PRAM_SIGNATURES: [&[u8]; 2] = [b"NuMc", b"Bugs"];

/// Extended-PRAM index of a traditional PRAM address (`$00`-`$13`).
pub const fn classic_index(addr: usize) -> usize {
    if addr < 0x10 {
        0x10 + addr
    } else {
        0x08 + (addr & 3)
    }
}

/// Does `pram` (256 bytes, extended-PRAM order) hold the ROM's validity marker?
pub fn pram_is_valid(pram: &[u8]) -> bool {
    pram.get(SP_VALID) == Some(&0xA8)
}

/// Bring a PRAM image saved by an older build into extended-PRAM order.
///
/// Those builds stored the traditional 20 bytes at indexes `$00`-`$13`, on
/// top of the extended bytes there (the `NuMc` signature among them). Returns
/// whether the image was in the old order. The four bytes under the signature
/// are cleared, so a ROM that uses the signature sets its defaults once.
pub fn migrate_pram(pram: &mut [u8; 256]) -> bool {
    if pram[SP_VALID] == 0xA8 || pram[0] != 0xA8 {
        return false;
    }
    let mut old = [0u8; 20];
    old.copy_from_slice(&pram[..20]);
    pram[..0x20].fill(0);
    for (addr, v) in old.into_iter().enumerate() {
        pram[classic_index(addr)] = v;
    }
    true
}

impl Rtc {
    pub fn new() -> Self {
        Self::default()
    }

    /// A clock whose PRAM already holds valid defaults, so the ROM does not
    /// have to initialise it on first boot.
    pub fn with_default_pram() -> Self {
        let mut r = Self::default();
        for (addr, v) in DEFAULT_PRAM.into_iter().enumerate() {
            r.pram[classic_index(addr)] = v;
        }
        r
    }

    /// Advance the seconds counter.
    pub fn tick_second(&mut self) {
        self.seconds = self.seconds.wrapping_add(1);
    }

    /// Level the chip drives on the data line (when the host is listening).
    pub fn data_out(&self) -> bool {
        // The chip changes the line on the falling clock edge: after the
        // first fall it shows bit 7, then one bit further after each fall.
        self.state == State::ReadData
            && (1..=8).contains(&self.out_idx)
            && (self.out >> (8 - self.out_idx)) & 1 != 0
    }

    /// Update the lines. `enb_low` = chip enabled (the Mac drives it active
    /// low), `data_in` = level the host drives on the data line.
    pub fn update(&mut self, enb_low: bool, clk: bool, data_in: bool) {
        if !enb_low {
            self.enabled = false;
            self.state = State::Idle;
            self.clk = clk;
            return;
        }
        if !self.enabled {
            self.enabled = true;
            self.state = State::Command;
            self.shift = 0;
            self.bits = 0;
        }
        let rising = clk && !self.clk;
        let falling = !clk && self.clk;
        self.clk = clk;
        if rising {
            self.rising_edge(data_in);
        } else if falling && self.state == State::ReadData && self.out_idx < 8 {
            self.out_idx += 1;
        }
    }

    fn rising_edge(&mut self, data_in: bool) {
        match self.state {
            State::Command | State::ExtAddr | State::WriteData => {
                self.shift = (self.shift << 1) | u8::from(data_in);
                self.bits += 1;
                if self.bits == 8 {
                    let byte = self.shift;
                    self.bits = 0;
                    self.shift = 0;
                    self.byte_received(byte);
                }
            }
            State::ReadData | State::Idle => {}
        }
    }

    fn byte_received(&mut self, byte: u8) {
        match self.state {
            State::Command => {
                self.cmd = byte;
                self.reading = byte & 0x80 != 0;
                if byte & 0x78 == 0x38 {
                    self.state = State::ExtAddr;
                    return;
                }
                self.addr = 0; // unused for non-PRAM registers
                self.begin_data();
            }
            State::ExtAddr => {
                let a = ((self.cmd & 7) << 5) | ((byte >> 2) & 0x1F);
                self.addr = a;
                self.cmd = 0x3A; // marks PRAM-by-address in begin_data
                self.begin_data();
            }
            State::WriteData => self.write_register(byte),
            _ => {}
        }
    }

    /// Resolve the register addressed by the current command.
    fn target(&self) -> Target {
        if self.cmd == 0x3A {
            return Target::Pram(self.addr);
        }
        let z = (self.cmd >> 2) & 0x1F;
        match z {
            // Commands 0x01..0x0D and 0x11..0x1D are two copies of the same
            // four seconds bytes: the ROM reads both and only trusts the
            // clock when they agree.
            0..=3 => Target::Seconds(z),
            4..=7 => Target::Seconds(z - 4),
            // The traditional PRAM addresses $10-$13 and $00-$0F are the
            // chip's bytes $08-$0B and $10-$1F: the same cells the extended
            // command reaches, not a second copy at the bottom (where the
            // extended PRAM's `NuMc` signature is).
            8..=11 => Target::Pram(z),
            12 => Target::Test,
            13 => Target::WriteProtect,
            16..=31 => Target::Pram(z),
            _ => Target::None,
        }
    }

    fn begin_data(&mut self) {
        if self.reading {
            if self.target() == Target::Pram(STARTUP_RECORD) {
                if let Some(r) = self.startup_record {
                    let at = usize::from(STARTUP_RECORD);
                    self.pram[at..at + 4].copy_from_slice(&r);
                    // Until a read with the extended PRAM signed: a ROM may
                    // read the record before it checks the signature, then
                    // reset the bytes (its own record included) and read
                    // again (the Quadra 700's does, on a blank PRAM).
                    if PRAM_SIGNATURES.contains(&&self.pram[XPRAM_SIG]) {
                        self.startup_record = None;
                    }
                }
            }
            self.out = match self.target() {
                Target::Seconds(i) => (self.seconds >> (8 * u32::from(i))) as u8,
                Target::Pram(a) => self.pram[usize::from(a)],
                Target::WriteProtect => u8::from(self.write_protect) << 7,
                _ => 0,
            };
            self.out_idx = 0;
            self.state = State::ReadData;
        } else {
            self.state = State::WriteData;
        }
    }

    fn write_register(&mut self, val: u8) {
        match self.target() {
            Target::WriteProtect => self.write_protect = val & 0x80 != 0,
            _ if self.write_protect => {}
            Target::Seconds(i) => {
                let sh = 8 * u32::from(i);
                self.seconds = (self.seconds & !(0xFF << sh)) | (u32::from(val) << sh);
            }
            Target::Pram(a) => self.pram[usize::from(a)] = val,
            _ => {}
        }
        self.state = State::Idle;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Seconds(u8),
    Pram(u8),
    Test,
    WriteProtect,
    None,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(rtc: &mut Rtc, byte: u8) {
        for i in (0..8).rev() {
            let bit = (byte >> i) & 1 != 0;
            rtc.update(true, false, bit);
            rtc.update(true, true, bit);
        }
    }

    fn recv(rtc: &mut Rtc) -> u8 {
        let mut v = 0;
        for _ in 0..8 {
            rtc.update(true, false, false);
            v = (v << 1) | u8::from(rtc.data_out());
            rtc.update(true, true, false);
        }
        v
    }

    #[test]
    fn pram_write_then_read() {
        let mut r = Rtc::new();
        send(&mut r, 0x35); // write-protect register
        send(&mut r, 0x00); // clear it
        r.update(false, false, false);
        send(&mut r, 0x41 + 4 * 3); // write PRAM[3]
        send(&mut r, 0xAB);
        r.update(false, false, false);
        send(&mut r, 0xC1 + 4 * 3); // read PRAM[3]
        assert_eq!(recv(&mut r), 0xAB);
    }

    /// The ROM clocks a bit as: clock low, clock high, then sample the data
    /// line. The first sample has to be bit 7.
    #[test]
    fn rom_style_reads_sample_after_the_rising_edge() {
        let mut r = Rtc::new();
        r.seconds = 0xE76F_8282;
        send(&mut r, 0x8D); // seconds, highest byte
        let mut v = 0;
        for _ in 0..8 {
            r.update(true, false, false);
            r.update(true, true, false);
            v = (v << 1) | u8::from(r.data_out());
        }
        assert_eq!(v, 0xE7);
    }

    #[test]
    fn the_alternate_seconds_registers_match_the_main_ones() {
        let mut r = Rtc::new();
        r.seconds = 0x0102_0304;
        for i in 0..4u8 {
            send(&mut r, 0x81 | (i << 2));
            let main = recv(&mut r);
            r.update(false, false, false);
            send(&mut r, 0x91 | (i << 2));
            let alt = recv(&mut r);
            r.update(false, false, false);
            assert_eq!(main, alt, "byte {i}");
            assert_eq!(main, r.seconds.to_le_bytes()[usize::from(i)]);
        }
    }

    #[test]
    fn seconds_read_and_protection() {
        let mut r = Rtc::new();
        r.seconds = 0x0102_0304;
        send(&mut r, 0x81);
        assert_eq!(recv(&mut r), 0x04);
        r.update(false, false, false);
        send(&mut r, 0x8D);
        assert_eq!(recv(&mut r), 0x01);
        r.update(false, false, false);
        send(&mut r, 0x01); // write seconds while protected: ignored
        send(&mut r, 0xFF);
        assert_eq!(r.seconds, 0x0102_0304);
    }

    /// The traditional commands and the extended command reach the same
    /// cells: `$00`-`$0F` at `$10`-`$1F`, `$10`-`$13` at `$08`-`$0B`.
    #[test]
    fn traditional_pram_addresses_alias_the_extended_bytes() {
        let mut r = Rtc::new();
        send(&mut r, 0x35);
        send(&mut r, 0x00);
        r.update(false, false, false);
        // The extended PRAM signature must survive every traditional write.
        r.pram[XPRAM_SIG].copy_from_slice(b"NuMc");
        for addr in 0..20u8 {
            let z = if addr < 16 {
                16 + addr
            } else {
                8 + (addr - 16)
            };
            send(&mut r, 0x01 | (z << 2));
            send(&mut r, 0x40 + addr);
            r.update(false, false, false);
        }
        assert_eq!(&r.pram[XPRAM_SIG], b"NuMc");
        for addr in 0..20u8 {
            let i = classic_index(usize::from(addr));
            assert_eq!(r.pram[i], 0x40 + addr, "traditional address {addr:#x}");
            // Read it back with the extended command.
            send(&mut r, 0xB8 | (i as u8 >> 5));
            send(&mut r, (i as u8 & 0x1F) << 2);
            assert_eq!(recv(&mut r), 0x40 + addr);
            r.update(false, false, false);
        }
        assert_eq!(classic_index(0), 0x10);
        assert_eq!(classic_index(0x0F), 0x1F);
        assert_eq!(classic_index(0x10), 0x08);
        assert_eq!(classic_index(0x13), 0x0B);
    }

    #[test]
    fn default_pram_is_valid_and_leaves_the_signature_bytes_alone() {
        let r = Rtc::with_default_pram();
        assert!(pram_is_valid(&r.pram));
        assert_eq!(r.pram[SP_VALID], 0xA8);
        assert_eq!(&r.pram[..8], &[0; 8]);
        assert_eq!(&r.pram[XPRAM_SIG], &[0; 4]);
        assert_eq!(&r.pram[0x08..0x0C], &DEFAULT_PRAM[16..]);
        assert_eq!(&r.pram[0x10..0x20], &DEFAULT_PRAM[..16]);
    }

    #[test]
    fn an_old_pram_image_is_migrated_once() {
        let mut old = [0u8; 256];
        old[..20].copy_from_slice(&DEFAULT_PRAM);
        old[0x8A] = 0x05;
        let mut p = old;
        assert!(!pram_is_valid(&p));
        assert!(migrate_pram(&mut p));
        assert_eq!(p, {
            let mut want = Rtc::with_default_pram().pram;
            want[0x8A] = 0x05;
            want
        });
        let again = p;
        assert!(!migrate_pram(&mut p), "already in the new order");
        assert_eq!(p, again);
        let mut blank = [0u8; 256];
        assert!(!migrate_pram(&mut blank));
    }

    /// The start-up record goes in at the ROM's reads of `$78`, over
    /// whatever its PRAM set-up left there, until one with the PRAM signed.
    #[test]
    fn the_startup_record_is_put_in_at_the_first_read_of_its_address() {
        let mut r = Rtc::new();
        r.startup_record = Some(startup_record_for_scsi(2));
        r.pram[0x78..0x7C].copy_from_slice(&[0; 4]);
        r.pram[XPRAM_SIG].copy_from_slice(&[0; 4]);
        let read = |r: &mut Rtc, a: u8| {
            r.update(false, false, false);
            send(r, 0x80 | 0x38 | (a >> 5));
            send(r, ((a & 0x1F) << 2) | 1);
            recv(r)
        };
        // The Quadra 700's ROM on a blank PRAM: it reads the record, signs
        // the PRAM and writes its own default (ID 0), then reads again.
        assert_eq!(read(&mut r, 0x78), 0xFF);
        assert!(r.startup_record.is_some(), "kept: the PRAM is not signed");
        r.pram[XPRAM_SIG].copy_from_slice(b"NuMc");
        r.pram[0x78..0x7C].copy_from_slice(&startup_record_for_scsi(0));
        read(&mut r, 0x78);
        assert_eq!(&r.pram[0x78..0x7C], &startup_record_for_scsi(2));
        assert_eq!(r.startup_record, None);
        // A signed PRAM (the Classic's): the first read.
        r.startup_record = Some(startup_record_for_scsi(2));
        r.pram[XPRAM_SIG].copy_from_slice(b"Bugs");
        r.pram[0x78..0x7C].copy_from_slice(&[0; 4]);
        assert_eq!(read(&mut r, 0x77), 0, "another address leaves it");
        assert!(r.startup_record.is_some());
        assert_eq!(read(&mut r, 0x78), 0xFF);
        assert_eq!(&r.pram[0x78..0x7C], &[0xFF, 0xFF, 0xFF, 0xDD]);
        assert_eq!(r.startup_record, None);
        r.pram[0x7B] = 0xDF;
        read(&mut r, 0x78);
        assert_eq!(r.pram[0x7B], 0xDF, "once only");
        assert_eq!(startup_record_for_scsi(0), [0xFF, 0xFF, 0xFF, 0xDF]);
    }

    #[test]
    fn extended_pram_address() {
        let mut r = Rtc::new();
        r.pram[0xA5] = 0x5A;
        // read: 0xB8 | high bits (0xA5 >> 5 = 5), then low 5 bits << 2
        send(&mut r, 0x80 | 0x38 | 5);
        send(&mut r, ((0xA5 & 0x1F) << 2) | 1);
        assert_eq!(recv(&mut r), 0x5A);
    }
}

/// serde for the 256-byte PRAM (arrays past 32 elements need help).
mod pram_bytes {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8; 256], s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 256], D::Error> {
        let v = Vec::<u8>::deserialize(d)?;
        v.try_into()
            .map_err(|_| serde::de::Error::custom("PRAM must be 256 bytes"))
    }
}
