//! The monitor on an Apple video connector, as the video card sees it: its
//! sense lines ([`Monitor`], Apple's sense codes) and its DDC2B channel, an
//! I2C EEPROM holding the display's EDID ([`Eeprom`]), which the Mac OS ATI
//! drivers read by bit-banging general-purpose pins of the chip (the Mach64's
//! `GP_IO` on the Beige G3, the Rage 128's `GPIO_MONID` on the Sawtooth G4).
//!
//! Found by decoding the driver's `GP_IO` writes: SCL is pin 12 (sense
//! line B), SDA pin 13 (sense line A), both open-drain (a line is pulled
//! low by setting its direction bit with the data bit clear and released by
//! clearing the direction bit). With nothing answering the driver sends
//! START, `$A0`, sees no acknowledge and sends STOP, again and again.
//!
//! [`Eeprom`] is a 24C02-style slave at address `$50` (`$A0` write, `$A1`
//! read): a write of one byte sets the address pointer, reads stream bytes
//! from it (wrapping at the image's end). [`edid`] builds the 128-byte EDID
//! 1.3 block of a monitor offering the modes from 640x480 to 1920x1080.

/// A monitor as its sense lines describe it (Apple's sense codes): which
/// of the lines A, B, C it grounds, and which lines each line pulls low
/// when it is driven low (the monitor's diodes). Line masks: bit 2 = A,
/// bit 1 = B, bit 0 = C.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Monitor {
    pub grounded: u8,
    /// What A, B and C pull low when driven low.
    pub pulls: [u8; 3],
}

impl Monitor {
    /// Nothing connected: every line stays high (sense code 7, extended
    /// code 3F).
    pub const NONE: Monitor = Monitor {
        grounded: 0,
        pulls: [0; 3],
    };
    /// A 20/21-inch multiple-scan display (sense code 6, extended code
    /// 23): the Mac OS offers 512x384 to 1024x768 and more as far as the
    /// video RAM goes.
    pub const MULTISCAN_21: Monitor = Monitor {
        grounded: 1,
        pulls: [0, 4, 0],
    };
    /// A 16/17-inch multiple-scan display (sense 6, extended 0B).
    pub const MULTISCAN_17: Monitor = Monitor {
        grounded: 1,
        pulls: [2, 0, 0],
    };
    /// A 14-inch multiple-scan display (sense 6, extended 03).
    pub const MULTISCAN_14: Monitor = Monitor {
        grounded: 1,
        pulls: [2, 4, 0],
    };
    /// A VGA/SVGA monitor (sense 7, extended 17).
    pub const VGA: Monitor = Monitor {
        grounded: 0,
        pulls: [2, 4, 0],
    };
    /// The 13-inch RGB display (sense 6, extended 3F... read as plain 6):
    /// 640x480 only.
    pub const RGB_13: Monitor = Monitor {
        grounded: 1,
        pulls: [0; 3],
    };
    /// The 21-inch RGB display (sense 0): 1152x870 only.
    pub const RGB_21: Monitor = Monitor {
        grounded: 7,
        pulls: [0; 3],
    };

    /// Driving line `driven` low pulls line `other` low (0 = A, 1 = B,
    /// 2 = C).
    pub fn linked(self, driven: usize, other: usize) -> bool {
        self.pulls[driven] & (4 >> other) != 0
    }
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor::MULTISCAN_21
    }
}

/// What the slave is doing on the bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Waiting for a START (or not addressed).
    #[default]
    Idle,
    /// Receiving the address byte.
    Address,
    /// Receiving the word address (the pointer).
    Pointer,
    /// Receiving data bytes (accepted and dropped: the EDID is read-only).
    Data,
    /// Sending bytes to the master.
    Send,
}

/// An EDID EEPROM on the DDC lines.
#[derive(Clone, Debug)]
pub struct Eeprom {
    pub image: Vec<u8>,
    state: State,
    /// Rising SCL edges in the current byte (1-9; 9 is the acknowledge).
    bit: u8,
    byte: u8,
    /// The byte being sent.
    out: u8,
    ptr: u8,
    /// The master acknowledged the last byte sent.
    acked: bool,
    /// The slave pulls SDA low.
    pub sda_low: bool,
    /// The last line levels seen (SCL, SDA), as the master drives them.
    lines: (bool, bool),
    /// Bytes read out (diagnostics).
    pub bytes_read: u64,
    /// After the eight header bytes of a read that began at address 0, go
    /// back to address 0, so that one read of 136 bytes is the header and
    /// then the whole block. Mac OS 9's driver for the PCI Rage 128 reads
    /// block 1 that way (it checks the eight bytes, then stores the next
    /// 128 from the start of its buffer) and gets the block turned by eight
    /// bytes from a memory that simply counts on; see docs/ppc-g3.md. Set
    /// by the card, off elsewhere.
    pub header_restart: bool,
    /// Bytes sent in the current read, and whether it began at address 0.
    run: u16,
    from_zero: bool,
}

impl Default for Eeprom {
    fn default() -> Self {
        Eeprom::new(edid())
    }
}

impl Eeprom {
    pub fn new(image: Vec<u8>) -> Eeprom {
        Eeprom {
            image,
            state: State::Idle,
            bit: 0,
            byte: 0,
            out: 0,
            ptr: 0,
            acked: false,
            sda_low: false,
            lines: (true, true),
            bytes_read: 0,
            header_restart: false,
            run: 0,
            from_zero: false,
        }
    }

    /// The lines as the master leaves them (true = high). Call after every
    /// change; the slave answers through [`Eeprom::sda_low`].
    pub fn lines(&mut self, scl: bool, sda: bool) {
        let (pscl, psda) = self.lines;
        self.lines = (scl, sda);
        if pscl && scl {
            if psda && !sda {
                // START (or a repeated START).
                self.state = State::Address;
                self.bit = 0;
                self.byte = 0;
                self.sda_low = false;
                return;
            }
            if !psda && sda {
                // STOP.
                self.state = State::Idle;
                self.sda_low = false;
                return;
            }
        }
        if !pscl && scl {
            self.rise(sda);
        } else if pscl && !scl {
            self.fall();
        }
    }

    fn rise(&mut self, sda: bool) {
        match self.state {
            State::Idle => {}
            State::Send => {
                self.bit += 1;
                if self.bit == 9 {
                    self.acked = !sda;
                }
            }
            _ => {
                if self.bit < 8 {
                    self.byte = self.byte << 1 | u8::from(sda);
                }
                self.bit += 1;
            }
        }
    }

    fn fall(&mut self) {
        match self.state {
            State::Idle => self.sda_low = false,
            State::Send => match self.bit {
                // The next data bit, most significant first.
                0..=7 => self.sda_low = (self.out << self.bit) & 0x80 == 0,
                // Let go for the master's acknowledge.
                8 => self.sda_low = false,
                _ => {
                    if self.acked {
                        self.load();
                    } else {
                        self.state = State::Idle;
                        self.sda_low = false;
                    }
                }
            },
            _ => match self.bit {
                8 => {
                    // A whole byte: acknowledge it (or not).
                    let ack = match self.state {
                        State::Address => self.byte >> 1 == 0x50 && !self.image.is_empty(),
                        _ => true,
                    };
                    self.sda_low = ack;
                    if !ack {
                        self.state = State::Idle;
                    }
                }
                9 => {
                    // The acknowledge clock is over.
                    self.sda_low = false;
                    let byte = self.byte;
                    self.bit = 0;
                    self.byte = 0;
                    match self.state {
                        State::Address if byte & 1 != 0 => {
                            self.state = State::Send;
                            self.run = 0;
                            self.from_zero = self.ptr == 0;
                            self.load();
                        }
                        State::Address => self.state = State::Pointer,
                        State::Pointer => {
                            self.ptr = byte;
                            self.state = State::Data;
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
        }
    }

    /// Put the next byte on the bus (its first bit goes out at once: SCL is
    /// low).
    fn load(&mut self) {
        if self.header_restart && self.from_zero && self.run == 8 {
            self.ptr = 0;
        }
        self.run = self.run.saturating_add(1);
        let len = self.image.len().max(1);
        self.out = self
            .image
            .get(usize::from(self.ptr) % len)
            .copied()
            .unwrap_or(0xFF);
        self.ptr = self.ptr.wrapping_add(1);
        self.bytes_read += 1;
        self.bit = 0;
        self.sda_low = self.out & 0x80 == 0;
    }
}

/// A detailed timing descriptor (18 bytes): pixel clock in kHz, then for
/// each axis active, blanking, sync offset and sync width, the image size
/// in millimetres and the sync polarities.
#[allow(clippy::too_many_arguments)] // the fields of the descriptor
fn detailed(
    khz: u32,
    (ha, hb, hso, hsw): (u32, u32, u32, u32),
    (va, vb, vso, vsw): (u32, u32, u32, u32),
    (hmm, vmm): (u32, u32),
    hpos: bool,
    vpos: bool,
) -> [u8; 18] {
    let clk = (khz / 10) as u16;
    [
        clk as u8,
        (clk >> 8) as u8,
        ha as u8,
        hb as u8,
        ((ha >> 8) << 4 | (hb >> 8)) as u8,
        va as u8,
        vb as u8,
        ((va >> 8) << 4 | (vb >> 8)) as u8,
        hso as u8,
        hsw as u8,
        ((vso & 15) << 4 | (vsw & 15)) as u8,
        ((hso >> 8) << 6 | (hsw >> 8) << 4 | (vso >> 4) << 2 | (vsw >> 4)) as u8,
        hmm as u8,
        vmm as u8,
        ((hmm >> 8) << 4 | (vmm >> 8)) as u8,
        0,
        0,
        // Digital separate sync with the polarities.
        0x18 | u8::from(vpos) << 2 | u8::from(hpos) << 1,
    ]
}

/// A display descriptor (18 bytes) of `tag` with 13 bytes of data.
fn descriptor(tag: u8, data: &[u8]) -> [u8; 18] {
    let mut d = [0u8; 18];
    d[3] = tag;
    d[5..5 + data.len().min(13)].copy_from_slice(&data[..data.len().min(13)]);
    d
}

/// The first 35 bytes of an EDID 1.3 block: the header, maker "EMU",
/// `product` and `serial`, made in 2026, an analog RGB monitor of
/// `size_cm`, gamma 2.2, DPMS, the preferred timing in the first
/// descriptor, GTF; the chromaticity of a typical CRT.
fn edid_header(product: u16, serial: u32, size_cm: (u8, u8)) -> Vec<u8> {
    let mut e = vec![0u8; 128];
    e[0..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
    // Manufacturer "EMU" (three 5-bit letters, A = 1), product, serial.
    let id = |c: u8| u16::from(c - b'A' + 1);
    let maker = id(b'E') << 10 | id(b'M') << 5 | id(b'U');
    e[8..10].copy_from_slice(&maker.to_be_bytes());
    e[10..12].copy_from_slice(&product.to_le_bytes());
    e[12..16].copy_from_slice(&serial.to_le_bytes());
    e[16] = 1; // week
    e[17] = (2026 - 1990) as u8;
    e[18] = 1; // EDID 1.3
    e[19] = 3;
    e[20] = 0x0E; // analog input: separate, composite and sync-on-green
    (e[21], e[22]) = size_cm;
    e[23] = 120; // gamma 2.2
                 // DPMS standby/suspend/off, RGB colour, preferred timing in the first
                 // descriptor, GTF.
    e[24] = 0xE0 | 0x08 | 0x02 | 0x01;
    e[25..35].copy_from_slice(&[0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54]);
    e
}

/// No extension blocks, and the checksum.
fn finish(e: &mut [u8]) {
    e[126] = 0;
    let sum = e[..127].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    e[127] = sum.wrapping_neg();
}

/// A mode's timing: pixel clock in kHz, each axis's active, blanking,
/// sync offset and sync width, and the sync polarities (horizontal,
/// vertical; true positive). The VESA (DMT) and Apple timings for the
/// sizes Macs use; any other size gets a reduced-blanking timing at
/// 60 Hz.
#[allow(clippy::type_complexity)] // the descriptor's fields
fn timing(w: u32, h: u32) -> (u32, (u32, u32, u32, u32), (u32, u32, u32, u32), bool, bool) {
    match (w, h) {
        (640, 480) => (25_175, (640, 160, 16, 96), (480, 45, 10, 2), false, false),
        (800, 600) => (40_000, (800, 256, 40, 128), (600, 28, 1, 4), true, true),
        // Apple's 16-inch mode, 75 Hz.
        (832, 624) => (57_283, (832, 320, 32, 64), (624, 43, 1, 3), false, false),
        (1024, 768) => (65_000, (1024, 320, 24, 136), (768, 38, 3, 6), false, false),
        // Apple's 21-inch mode, 75 Hz.
        (1152, 870) => (100_000, (1152, 304, 32, 128), (870, 45, 3, 3), false, false),
        (1280, 960) => (108_000, (1280, 520, 96, 112), (960, 40, 1, 3), true, true),
        // 75 Hz: the CRT mode, and an established timing.
        (1280, 1024) => (135_000, (1280, 408, 16, 144), (1024, 42, 1, 3), true, true),
        (1600, 1200) => (162_000, (1600, 560, 64, 192), (1200, 50, 1, 3), true, true),
        _ => {
            let (hb, vb) = (160, (h / 25).max(23));
            let khz = (w + hb) * (h + vb) * 60 / 1000;
            (khz, (w, hb, 48, 32), (h, vb, 3, 6), true, false)
        }
    }
}

/// The EDID of a monitor of one size, as the Desktop (CRT) scale's CRT
/// size makes it: `w` by `h` is its preferred (first) timing, and it
/// offers only the modes that fit on it (the established and standard
/// timings no wider or taller), 1024x768 as a second detailed timing when
/// it fits. Its picture is 72 dots an inch at that size (1280x1024 is 45 by
/// 36 cm, a 21-inch tube): Mac OS 9.2.2's ATI driver starts a monitor it
/// has not seen in the mode closest to 72 dpi on the picture's size, not in
/// the preferred timing (at 0.28 mm a pixel it chose one mode down: 832x624
/// on a 1024x768 monitor, 1152x870 on 1280x1024, 1280x1024 on 1600x1200).
/// The product code and serial come from the size, so another size is a
/// monitor the Mac OS has not seen.
pub fn edid_for(w: u32, h: u32) -> Vec<u8> {
    // 72 dpi: 25.4 / 72 mm a pixel.
    let mm = |px: u32| px * 254 / 720;
    let cm = |px: u32| mm(px).div_ceil(10).min(255) as u8;
    let product = 0x0A00 ^ ((w as u16).wrapping_mul(31) ^ h as u16);
    let mut e = edid_header(product, w << 16 | h, (cm(w), cm(h)));
    let fits = |(mw, mh): (u32, u32)| mw <= w && mh <= h;
    let established: [((u32, u32), usize, u8); 6] = [
        ((640, 480), 35, 0x20),
        ((800, 600), 35, 0x01),
        ((832, 624), 36, 0x20),
        ((1024, 768), 36, 0x08),
        ((1152, 870), 37, 0x80),
        ((1280, 1024), 36, 0x01),
    ];
    for (size, byte, bit) in established {
        if fits(size) {
            e[byte] |= bit;
        }
    }
    // Standard timings, 60 Hz; unused slots are 01 01.
    let standard: [((u32, u32), u8); 8] = [
        ((1280, 1024), 2),
        ((1280, 960), 1),
        ((1600, 1200), 1),
        ((1280, 800), 0),
        ((1440, 900), 0),
        ((1680, 1050), 0),
        ((1920, 1080), 3),
        ((1920, 1200), 0),
    ];
    let mut slot = 0;
    e[38..54].fill(1);
    for ((sw, sh), aspect) in standard {
        if fits((sw, sh)) {
            e[38 + 2 * slot] = (sw / 8 - 31) as u8;
            e[39 + 2 * slot] = aspect << 6;
            slot += 1;
        }
    }
    let size_mm = (mm(w), mm(h));
    let detail = |(mw, mh): (u32, u32)| {
        let (khz, ht, vt, hpos, vpos) = timing(mw, mh);
        detailed(khz, ht, vt, size_mm, hpos, vpos)
    };
    let second = if (w, h) != (1024, 768) && fits((1024, 768)) {
        detail((1024, 768))
    } else {
        descriptor(0x10, &[])
    };
    // Range limits: 50-85 Hz vertical, 30 kHz up horizontal, the pixel
    // clock the preferred timing needs (at least 170 MHz).
    let (khz, (ha, hb, ..), ..) = timing(w, h);
    let line_khz = khz.div_ceil(ha + hb).clamp(94, 255);
    let max_mhz = khz.div_ceil(10_000).clamp(17, 255);
    let range = descriptor(
        0xFD,
        &[
            50,
            85,
            30,
            line_khz as u8,
            max_mhz as u8,
            0,
            0x0A,
            0x20,
            0x20,
            0x20,
            0x20,
            0x20,
            0x20,
        ],
    );
    let name = descriptor(0xFC, b"Anubus CRT\n  ");
    for (k, d) in [detail((w, h)), second, range, name].iter().enumerate() {
        e[54 + 18 * k..72 + 18 * k].copy_from_slice(d);
    }
    finish(&mut e);
    e
}

/// The EDID 1.3 block of the emulated monitor: a multiple-scan display
/// whose preferred mode is 1024x768 at 60 Hz (what the Mac OS switches a
/// newly seen monitor to; the larger modes are chosen in Monitors). Established timings:
/// 640x480 and 800x600 at 60 Hz, 1024x768 at 60 Hz, Apple's 1152x870 at
/// 75 Hz. Standard timings: 1280x1024, 1600x1200, 1920x1080, 1280x960,
/// 1440x900, 1680x1050, 1280x800, 1920x1200, all at 60 Hz. Detailed
/// timings: 1024x768 (VESA, 65 MHz) and 1600x1200 (VESA, 162 MHz). The Mac
/// OS 9 ATI Rage II+ driver offers 640x480 to 1600x1200 from this; it has
/// no 1920x1080 timing (16:9 modes are in the standard timings for drivers
/// that do).
pub fn edid() -> Vec<u8> {
    let mut e = edid_header(0x0924, 1, (53, 30));
    e[35] = 0x21; // 640x480 at 60, 800x600 at 60
    e[36] = 0x08; // 1024x768 at 60
    e[37] = 0x80; // 1152x870 at 75 (Apple)
                  // Standard timings: (width / 8 - 31), aspect (00 16:10, 01 4:3,
                  // 10 5:4, 11 16:9) << 6 | (refresh - 60).
    let standard: [(u32, u8); 8] = [
        (1280, 2),
        (1600, 1),
        (1920, 3),
        (1280, 1),
        (1440, 0),
        (1680, 0),
        (1280, 0),
        (1920, 0),
    ];
    for (k, (w, aspect)) in standard.iter().enumerate() {
        e[38 + 2 * k] = (w / 8 - 31) as u8;
        e[39 + 2 * k] = aspect << 6;
    }
    let d1 = detailed(
        65_000,
        (1024, 320, 24, 136),
        (768, 38, 3, 6),
        (531, 398),
        false,
        false,
    );
    let d2 = detailed(
        162_000,
        (1600, 560, 64, 192),
        (1200, 50, 1, 3),
        (531, 398),
        true,
        true,
    );
    // Range limits: 50-85 Hz vertical, 30-94 kHz horizontal, 170 MHz.
    let range = descriptor(
        0xFD,
        &[
            50, 85, 30, 94, 17, 0, 0x0A, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20,
        ],
    );
    let name = descriptor(0xFC, b"Emulated DDC\n");
    for (k, d) in [d1, d2, range, name].iter().enumerate() {
        e[54 + 18 * k..72 + 18 * k].copy_from_slice(d);
    }
    finish(&mut e);
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive the bus as the master: (SCL, SDA) levels in turn; the line
    /// SDA reads is the master's AND the slave's.
    struct Master<'a>(&'a mut Eeprom);

    impl Master<'_> {
        fn set(&mut self, scl: bool, sda: bool) {
            self.0.lines(scl, sda);
        }
        fn start(&mut self) {
            self.set(true, true);
            self.set(true, false);
            self.set(false, false);
        }
        fn stop(&mut self) {
            self.set(false, false);
            self.set(true, false);
            self.set(true, true);
        }
        /// Send a byte; true if the slave acknowledged it.
        fn send(&mut self, b: u8) -> bool {
            for k in 0..8 {
                let bit = b & (0x80 >> k) != 0;
                self.set(false, bit);
                self.set(true, bit);
                self.set(false, bit);
            }
            self.set(false, true);
            self.set(true, true);
            let ack = self.0.sda_low;
            self.set(false, true);
            ack
        }
        /// Read a byte and acknowledge it (or not, for the last one).
        fn read(&mut self, ack: bool) -> u8 {
            let mut v = 0u8;
            for _ in 0..8 {
                self.set(false, true);
                self.set(true, true);
                v = v << 1 | u8::from(!self.0.sda_low);
                self.set(false, true);
            }
            self.set(false, !ack);
            self.set(true, !ack);
            self.set(false, !ack);
            v
        }
    }

    #[test]
    fn the_edid_is_a_valid_1_3_block_with_the_large_modes() {
        let e = edid();
        assert_eq!(e.len(), 128);
        assert_eq!(&e[0..8], &[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        assert_eq!(e.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
        assert_eq!((e[18], e[19]), (1, 3));
        // The preferred timing: 1024x768, 65 MHz.
        assert_eq!(u16::from_le_bytes([e[54], e[55]]), 6_500);
        assert_eq!(u32::from(e[56]) | u32::from(e[58] >> 4) << 8, 1024);
        assert_eq!(u32::from(e[59]) | u32::from(e[61] >> 4) << 8, 768);
        // 1920x1080 at 60 Hz among the standard timings (16:9).
        assert!(e[38..54]
            .chunks(2)
            .any(|t| t == [(1920u32 / 8 - 31) as u8, 0xC0]));
        // 1600x1200 second.
        assert_eq!(u32::from(e[74]) | u32::from(e[76] >> 4) << 8, 1600);
        assert_eq!(&e[113..126], b"Emulated DDC\n");
    }

    /// The Desktop (CRT) scale's monitor: its size is the preferred
    /// timing, and it offers nothing larger.
    #[test]
    fn a_crt_of_one_size_prefers_it_and_offers_only_what_fits() {
        let active = |e: &[u8], at: usize| {
            (
                u32::from(e[at + 2]) | u32::from(e[at + 4] >> 4) << 8,
                u32::from(e[at + 5]) | u32::from(e[at + 7] >> 4) << 8,
            )
        };
        let clock = |e: &[u8], at: usize| u16::from_le_bytes([e[at], e[at + 1]]);
        let valid = |e: &[u8]| {
            e.len() == 128
                && e[..8] == [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]
                && e.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0
        };
        let e = edid_for(1280, 1024);
        assert!(valid(&e));
        assert_eq!((active(&e, 54), clock(&e, 54)), ((1280, 1024), 13_500));
        assert_eq!(active(&e, 72), (1024, 768), "the second timing");
        // 640x480, 800x600, 832x624, 1024x768, 1152x870, 1280x1024 at 75.
        assert_eq!(e[35..38], [0x21, 0x29, 0x80]);
        let standard: Vec<_> = e[38..54].chunks(2).map(|t| (t[0], t[1])).collect();
        let code = |w: u32, aspect: u8| ((w / 8 - 31) as u8, aspect << 6);
        assert_eq!(
            standard[..3],
            [code(1280, 2), code(1280, 1), code(1280, 0)],
            "5:4, 4:3, 16:10"
        );
        assert!(standard[3..].iter().all(|&t| t == (1, 1)), "nothing larger");
        assert_eq!(
            &e[113..126],
            b"Anubus CRT
  "
        );
        // 45 by 36 cm at 72 dpi; the detailed timing in millimetres.
        assert_eq!((e[21], e[22]), (46, 37));
        assert_eq!((e[66], e[67], e[68]), (0xC3, 0x69, 0x11), "451 by 361 mm");

        let s = edid_for(800, 600);
        assert!(valid(&s));
        assert_eq!((active(&s, 54), clock(&s, 54)), ((800, 600), 4_000));
        assert_eq!(s[35..38], [0x21, 0, 0]);
        assert!(s[38..54].iter().all(|&b| b == 1));
        assert_eq!(s[72 + 3], 0x10, "no second timing: a dummy descriptor");
        // Another size is another monitor to the Mac OS.
        assert_ne!(s[10..16], e[10..16]);
        assert_ne!(edid_for(1280, 1024)[10..12], edid()[10..12]);

        // A size with no standard timing: reduced blanking at 60 Hz.
        let o = edid_for(1360, 768);
        assert!(valid(&o));
        assert_eq!(active(&o, 54), (1360, 768));
        assert_eq!(
            clock(&o, 54),
            ((1360 + 160) * (768 + 30) * 60 / 10_000) as u16
        );
    }

    /// The PCI Rage 128 driver's read of block 1: the pointer set to 0 in
    /// a transfer of its own, then one read of 136 bytes. With the card's
    /// setting the last 128 are the block; without it they are the block
    /// turned by eight bytes. A read from another address is not changed.
    #[test]
    fn a_read_of_the_header_and_then_the_block_gets_the_whole_block() {
        let stream = |restart: bool, from: u8, n: usize| {
            let mut e = Eeprom::new(edid());
            e.header_restart = restart;
            let mut m = Master(&mut e);
            m.start();
            assert!(m.send(0xA0));
            assert!(m.send(from));
            m.stop();
            m.start();
            assert!(m.send(0xA1));
            (0..n).map(|k| m.read(k + 1 < n)).collect::<Vec<u8>>()
        };
        let block = edid();
        let got = stream(true, 0, 136);
        assert_eq!(got[..8], block[..8]);
        assert_eq!(got[8..], block[..]);
        let plain = stream(false, 0, 136);
        assert_eq!(plain[8..128], block[8..]);
        assert_eq!(plain[128..], block[..8], "the memory wraps");
        assert_eq!(stream(true, 8, 16), block[8..24]);
    }

    #[test]
    fn the_eeprom_answers_a_ddc_read_at_a0() {
        let mut eeprom = Eeprom::default();
        let image = eeprom.image.clone();
        let mut m = Master(&mut eeprom);
        // Another address is not acknowledged.
        m.start();
        assert!(!m.send(0xA8));
        m.stop();
        // Set the pointer to 0, then read the block with a repeated START.
        m.start();
        assert!(m.send(0xA0), "address acknowledged");
        assert!(m.send(0x00), "pointer acknowledged");
        m.start();
        assert!(m.send(0xA1));
        let got: Vec<u8> = (0..128).map(|k| m.read(k < 127)).collect();
        m.stop();
        assert_eq!(got, image);
        // A read without setting the pointer goes on from where it was
        // (wrapping at the end of the image).
        m.start();
        assert!(m.send(0xA1));
        assert_eq!(m.read(false), image[0]);
        m.stop();
        assert!(!eeprom.sda_low, "the line is released");
    }
}
