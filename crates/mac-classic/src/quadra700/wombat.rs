//! The "Wombat" logic board of the Macintosh Quadra 650 and Quadra 800 (and
//! the Centris 650, Centris 610 and Quadra 610, which share it): the
//! Quadra 700's devices behind two newer chips. The IOSB I/O chip carries
//! VIA1, a pseudo-VIA2, the SCC, the 53C96 at `$1_0000` with its pseudo-DMA
//! port at `$1_0100`, the EASC, SWIM2, its own configuration registers at
//! `$1_8000` and the machine ID at `$5FFF_FFFC`. The djMEMC memory controller
//! has its registers at `$E000` of the I/O block, overlays the ROM at 0 until
//! the ROM is read at its own address, and contains the DAFB II video (the
//! Quadra 700's DAFB at the same addresses, version 3, 1 MB of video RAM).
//! ADB goes through VIA1's shift register and the clock and parameter RAM
//! are the classic RTC on VIA1 port B, as on the Quadra 700.
//!
//! The model is told by VIA1 port A (PA6, PA4, PA2, PA1); the ID register
//! reads `$A55A_2BAD` on every machine of the family. The map follows MAME's
//! `macquadra800.cpp`, `iosb.cpp` and `djmemc.cpp`; `docs/quadra-800.md` has
//! what was found.

/// A machine on the Wombat board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Wombat {
    /// Macintosh Quadra 650: 33 MHz 68040.
    Quadra650,
    /// Macintosh Quadra 800: 33 MHz 68040.
    Quadra800,
    /// Macintosh Centris 650: the Quadra 650's board at 25 MHz.
    Centris650,
    /// Macintosh Centris 610: 20 MHz 68LC040 (no FPU), the small case with
    /// 4 MB on the board and two SIMM slots.
    Centris610,
    /// Macintosh Quadra 610: the Centris 610 with a 25 MHz 68040.
    Quadra610,
}

impl Wombat {
    /// Every machine on the board.
    pub const ALL: [Wombat; 5] = [
        Wombat::Centris610,
        Wombat::Quadra610,
        Wombat::Centris650,
        Wombat::Quadra650,
        Wombat::Quadra800,
    ];

    /// VIA1 port A as the board drives it: PA7 high and the model on PA6,
    /// PA4, PA2 and PA1, as the ROM's ProductInfo records match them (mask
    /// `$56`): the Quadra 800 `$12`, the Quadra 650 `$52`, the Centris 650
    /// `$46`, the Centris 610 `$40`, the Quadra 610 `$44`.
    pub fn via_pa(self) -> u8 {
        0x80 | match self {
            Wombat::Quadra800 => 0x12,
            Wombat::Quadra650 => 0x52,
            Wombat::Centris650 => 0x46,
            Wombat::Centris610 => 0x40,
            Wombat::Quadra610 => 0x44,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Wombat::Quadra650 => "Macintosh Quadra 650",
            Wombat::Quadra800 => "Macintosh Quadra 800",
            Wombat::Centris650 => "Macintosh Centris 650",
            Wombat::Centris610 => "Macintosh Centris 610",
            Wombat::Quadra610 => "Macintosh Quadra 610",
        }
    }

    /// The Gestalt machine type the ROM reports (its box flag plus 6).
    pub fn gestalt(self) -> u32 {
        match self {
            Wombat::Quadra650 => 36,
            Wombat::Quadra800 => 35,
            Wombat::Centris650 => 30,
            Wombat::Centris610 => 52,
            Wombat::Quadra610 => 53,
        }
    }

    /// The processor clock.
    pub fn hz(self) -> u32 {
        match self {
            Wombat::Quadra650 | Wombat::Quadra800 => WOMBAT_HZ,
            Wombat::Centris650 | Wombat::Quadra610 => 25_000_000,
            Wombat::Centris610 => 20_000_000,
        }
    }

    /// Whether the 68040 has its FPU: the Centris 610's 68LC040 has none.
    pub fn has_fpu(self) -> bool {
        self != Wombat::Centris610
    }

    /// The memory soldered to the board (bank 0): 4 MB on the 610s, 8 MB
    /// on the others.
    pub fn onboard(self) -> u32 {
        match self {
            Wombat::Centris610 | Wombat::Quadra610 => 4 << 20,
            _ => WOMBAT_ONBOARD,
        }
    }

    /// The SIMM slots: two in the 610s' small case, four in the others.
    pub fn simm_slots(self) -> usize {
        match self {
            Wombat::Centris610 | Wombat::Quadra610 => 2,
            _ => WOMBAT_SIMM_SLOTS,
        }
    }

    /// The largest memory: the board's own and every slot's 32 MB SIMM
    /// (68 MB on the 610s, 136 MB on the others).
    pub fn max_ram(self) -> usize {
        self.onboard() as usize + self.simm_slots() * (32 << 20)
    }
}

/// The processor clock of the Quadra 650 and 800.
pub const WOMBAT_HZ: u32 = 33_000_000;
/// The DAFB II's video RAM (the most the board takes).
pub const WOMBAT_VRAM: usize = 0x10_0000;
/// What the IOSB answers at `$5FFF_0000`-`$5FFF_FFFF`: the low half is
/// "2BAD" on every machine; the VIA pins tell the model.
pub const IOSB_ID: u32 = 0xA55A_2BAD;
/// The DAFB II's version (register `$2C`, bits 9 and up).
pub const DAFB_II_VERSION: u32 = 3;
/// The memory soldered to the Quadra 650's and 800's board (bank 0).
pub const WOMBAT_ONBOARD: u32 = 8 << 20;
/// The Quadra 650's and 800's SIMM slots, one bank each, and the sizes
/// they take.
pub const WOMBAT_SIMM_SLOTS: usize = 4;
pub const WOMBAT_SIMM_SIZES: [u32; 4] = [32 << 20, 16 << 20, 8 << 20, 4 << 20];
/// The Quadra 650's and 800's largest memory: 8 MB on the board and four
/// 32 MB SIMMs.
pub const WOMBAT_MAX_RAM: usize = 136 << 20;
/// djMEMC places and sizes memory in units of 4 MB.
const BANK_UNIT: u32 = 4 << 20;

/// The banks that make `total` bytes of memory on `model`: the memory on
/// the board, then the SIMMs, largest first (the fewest that add up).
/// `None` when no combination of the model's SIMM slots of 4, 8, 16 or
/// 32 MB makes the total.
pub fn wombat_banks(model: Wombat, total: usize) -> Option<Vec<u32>> {
    let onboard = model.onboard();
    let mut left = u32::try_from(total.checked_sub(onboard as usize)?).ok()?;
    let mut banks = vec![onboard];
    for _ in 0..model.simm_slots() {
        if left == 0 {
            break;
        }
        let simm = WOMBAT_SIMM_SIZES.into_iter().find(|&s| s <= left)?;
        banks.push(simm);
        left -= simm;
    }
    (left == 0).then_some(banks)
}

/// Every memory size `model` can have (MB, ascending).
pub fn wombat_ram_sizes_mb(model: Wombat) -> Vec<u32> {
    (1..=(model.max_ram() >> 20) as u32)
        .filter(|&mb| wombat_banks(model, (mb as usize) << 20).is_some())
        .collect()
}

/// The station address of the Quadra 650/800's Ethernet (in Apple's block
/// `08:00:07`).
pub const WOMBAT_MAC: [u8; 6] = [0x08, 0x00, 0x07, 0x12, 0x34, 0x56];

/// The address PROM at `$8000` of the I/O block: the six bytes with their
/// bits reversed, a zero, then the inverse of the six bytes' XOR (the
/// `.ENET` driver checks it and refuses to open without it).
pub fn wombat_mac_prom(i: u32) -> u8 {
    match i {
        0..=5 => WOMBAT_MAC[i as usize].reverse_bits(),
        7 => !WOMBAT_MAC.iter().fold(0, |a, b| a ^ b.reverse_bits()),
        _ => 0,
    }
}

/// djMEMC's registers: interleave, banks 0-9, memory top, configuration,
/// refresh (14 long words at `$E000` of the I/O block, 4 bytes apart).
const DJMEMC_REGS: usize = 14;
/// The IOSB's configuration registers: 16-bit, `$80` apart in
/// `$1_8000`-`$1_9FFF`.
const IOSB_REGS: usize = 0x2000 >> 7;

/// What the board adds to the Quadra 700's bus. Saved after the machine
/// (see `Quadra700::save_state`) so that states of the Quadra 700 and 900
/// keep their format.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WombatState {
    /// The machine, `None` on the Quadra 700 and 900.
    pub model: Option<Wombat>,
    /// djMEMC's registers. Nothing in them is decoded (the memory is one
    /// block); they read back as written, which the ROM and A/UX expect.
    pub djmemc: Vec<u32>,
    /// The IOSB's configuration registers, read back as written (index 2,
    /// `$1_8100`, sets the SCSI DMA timing, which is not modelled).
    pub iosb: Vec<u16>,
    /// The sizes of the memory banks (bank 0 on the board, then the SIMMs),
    /// stored one after the other in the bus's RAM.
    pub banks: Vec<u32>,
    /// The built-in Ethernet (registers at `$A000`).
    pub sonic: mac_devices::sonic::Sonic,
    /// The banks sit one after the other from address 0 in their order, so
    /// a physical address is its offset in the bus's RAM (true once the
    /// ROM has sized them). Worked out again after every bank register
    /// write and after a state loads.
    #[serde(skip)]
    pub packed: bool,
}

impl WombatState {
    /// The board's registers as at power-on, with the memory `banks` (see
    /// [`wombat_banks`]).
    pub fn new(model: Option<Wombat>) -> Self {
        Self::with_banks(model, Vec::new())
    }

    pub fn with_banks(model: Option<Wombat>, banks: Vec<u32>) -> Self {
        let mut w = WombatState {
            model,
            djmemc: vec![0; DJMEMC_REGS],
            iosb: vec![0; IOSB_REGS],
            banks,
            sonic: mac_devices::sonic::Sonic::new(),
            packed: false,
        };
        w.update_packing();
        w
    }

    /// Where bank `k` starts, from its djMEMC register (`$04` + 4k: the
    /// base in 4 MB units in the low byte; the ROM sets bit 8 as well).
    fn bank_base(&self, k: usize) -> u32 {
        (self.djmemc.get(1 + k).copied().unwrap_or(0) & 0xFF) * BANK_UNIT
    }

    /// Work out [`Self::packed`] from the bank registers.
    pub fn update_packing(&mut self) {
        let mut at = 0u32;
        let mut packed = true;
        for k in 0..self.banks.len() {
            if self.bank_base(k) != at {
                packed = false;
            }
            at += self.banks[k];
        }
        self.packed = packed;
    }

    /// The offset in the bus's RAM of physical address `a` below
    /// `$4000_0000`, through djMEMC's bank bases; `None` where no bank
    /// answers (reads there give 0, writes are lost: the ROM's sizing
    /// looks past each bank's end in its 64 MB window).
    pub fn ram_offset(&self, a: u32) -> Option<usize> {
        let mut store = 0u32;
        for (k, &size) in self.banks.iter().enumerate() {
            let base = self.bank_base(k);
            if a >= base && a - base < size {
                return Some((store + (a - base)) as usize);
            }
            store += size;
        }
        None
    }

    /// A byte of a board register at `off` of the I/O block: djMEMC at
    /// `$E000`-`$FFFF` (byte lanes of its long words; above the last one
    /// reads 0) and the IOSB's at `$1_8000`-`$1_9FFF` (byte lanes of
    /// 16-bit registers). `None` for any other offset.
    pub fn read(&self, off: u32) -> Option<u8> {
        match off {
            0xE000..=0xFFFF => {
                let i = ((off - 0xE000) >> 2) as usize;
                let w = self.djmemc.get(i).copied().unwrap_or(0);
                Some((w >> (8 * (3 - (off & 3)))) as u8)
            }
            0x1_8000..=0x1_9FFF => {
                let i = ((off - 0x1_8000) >> 7) as usize;
                let w = self.iosb.get(i).copied().unwrap_or(0);
                Some(if off & 1 == 0 {
                    (w >> 8) as u8
                } else {
                    w as u8
                })
            }
            _ => None,
        }
    }

    /// Write a byte of a board register; false for an offset that is not one.
    pub fn write(&mut self, off: u32, v: u8) -> bool {
        match off {
            0xE000..=0xFFFF => {
                let i = ((off - 0xE000) >> 2) as usize;
                if let Some(w) = self.djmemc.get_mut(i) {
                    let shift = 8 * (3 - (off & 3));
                    *w = (*w & !(0xFF << shift)) | (u32::from(v) << shift);
                }
                if (1..=10).contains(&i) {
                    self.update_packing();
                }
                true
            }
            0x1_8000..=0x1_9FFF => {
                let i = ((off - 0x1_8000) >> 7) as usize;
                if let Some(w) = self.iosb.get_mut(i) {
                    *w = if off & 1 == 0 {
                        (*w & 0x00FF) | (u16::from(v) << 8)
                    } else {
                        (*w & 0xFF00) | u16::from(v)
                    };
                }
                true
            }
            _ => false,
        }
    }

    /// The board's registers wider than a byte, which take accesses of
    /// their own width (not the byte-wide devices' copies on every lane):
    /// djMEMC's, the IOSB's and the Sonic's.
    pub fn is_wide(off: u32) -> bool {
        matches!(off, 0xA000..=0xA0FF | 0xE000..=0xFFFF | 0x1_8000..=0x1_9FFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_prom_is_bit_reversed_with_an_inverted_check_byte() {
        let prom: Vec<u8> = (0..8).map(wombat_mac_prom).collect();
        assert_eq!(&prom[..3], &[0x10, 0x00, 0xE0], "08:00:07 reversed");
        assert_eq!(prom[6], 0);
        assert_eq!(prom[..6].iter().fold(prom[7], |a, b| a ^ b), 0xFF);
    }

    #[test]
    fn the_model_is_on_via1_port_a() {
        assert_eq!(Wombat::Quadra800.via_pa(), 0x92);
        assert_eq!(Wombat::Quadra650.via_pa(), 0xD2);
    }

    #[test]
    fn memory_is_the_board_s_8_mb_and_up_to_four_simms() {
        let q = Wombat::Quadra800;
        assert_eq!(wombat_banks(q, 8 << 20), Some(vec![8 << 20]));
        assert_eq!(wombat_banks(q, 40 << 20), Some(vec![8 << 20, 32 << 20]));
        assert_eq!(
            wombat_banks(q, 136 << 20),
            Some(vec![8 << 20, 32 << 20, 32 << 20, 32 << 20, 32 << 20])
        );
        assert_eq!(
            wombat_banks(q, 68 << 20),
            Some(vec![8 << 20, 32 << 20, 16 << 20, 8 << 20, 4 << 20])
        );
        assert_eq!(wombat_banks(q, 4 << 20), None, "less than the board's own");
        assert_eq!(
            wombat_banks(q, 140 << 20),
            None,
            "more than four SIMMs hold"
        );
        let sizes = wombat_ram_sizes_mb(q);
        assert_eq!(sizes.first(), Some(&8));
        assert_eq!(sizes.last(), Some(&136));
        assert!(sizes.iter().all(|mb| mb % 4 == 0));
    }

    #[test]
    fn the_610s_have_4_mb_on_the_board_and_two_simm_slots() {
        for m in [Wombat::Centris610, Wombat::Quadra610] {
            assert_eq!(wombat_banks(m, 4 << 20), Some(vec![4 << 20]));
            assert_eq!(
                wombat_banks(m, 68 << 20),
                Some(vec![4 << 20, 32 << 20, 32 << 20])
            );
            assert_eq!(wombat_banks(m, 72 << 20), None, "a third SIMM");
            assert_eq!(wombat_banks(m, 2 << 20), None);
            let sizes = wombat_ram_sizes_mb(m);
            assert_eq!(sizes.first(), Some(&4));
            assert_eq!(sizes.last(), Some(&68));
            assert_eq!(m.max_ram(), 68 << 20);
        }
        assert_eq!(Wombat::Centris650.max_ram(), 136 << 20);
        assert_eq!(wombat_ram_sizes_mb(Wombat::Centris650).first(), Some(&8));
    }

    #[test]
    fn each_model_has_its_clock_fpu_and_gestalt_id() {
        use Wombat::*;
        let want = [
            (Centris610, 20, false, 52, 0xC0),
            (Quadra610, 25, true, 53, 0xC4),
            (Centris650, 25, true, 30, 0xC6),
            (Quadra650, 33, true, 36, 0xD2),
            (Quadra800, 33, true, 35, 0x92),
        ];
        for (m, mhz, fpu, gestalt, pa) in want {
            assert_eq!(m.hz(), mhz * 1_000_000, "{m:?}");
            assert_eq!(m.has_fpu(), fpu, "{m:?}");
            assert_eq!(m.gestalt(), gestalt, "{m:?}");
            assert_eq!(m.via_pa(), pa, "{m:?}");
            // The ROM's ProductInfo match: the ID bits under mask $56.
            assert_eq!(m.via_pa() & 0x56, pa & 0x7F, "{m:?}");
        }
        assert_eq!(Wombat::ALL.len(), want.len());
    }

    #[test]
    fn addresses_go_through_the_bank_bases_until_the_rom_packs_the_banks() {
        let mut w = WombatState::with_banks(Some(Wombat::Quadra800), vec![8 << 20, 32 << 20]);
        // The ROM's first layout: bank k in the k-th 64 MB window.
        for k in 0..10u32 {
            for (i, b) in (0x100 + 0x10 * k).to_be_bytes().into_iter().enumerate() {
                w.write(0xE004 + 4 * k + i as u32, b);
            }
        }
        assert!(!w.packed);
        assert_eq!(w.ram_offset(0x10), Some(0x10));
        assert_eq!(w.ram_offset(8 << 20), None, "past the board's bank");
        assert_eq!(w.ram_offset(64 << 20), Some(8 << 20), "bank 1's first byte");
        assert_eq!(w.ram_offset((96 << 20) - 1), Some((40 << 20) - 1));
        assert_eq!(w.ram_offset(96 << 20), None);
        // Packed: bank 1 right after bank 0 (its base 2 units of 4 MB).
        for (i, b) in 0x102u32.to_be_bytes().into_iter().enumerate() {
            w.write(0xE008 + i as u32, b);
        }
        assert!(w.packed);
        assert_eq!(w.ram_offset(8 << 20), Some(8 << 20));
    }

    #[test]
    fn djmemc_and_iosb_registers_read_back_by_byte_lane() {
        let mut w = WombatState::new(Some(Wombat::Quadra800));
        for (i, b) in [0x12u8, 0x34, 0x56, 0x78].into_iter().enumerate() {
            assert!(w.write(0xE02C + i as u32, b));
        }
        assert_eq!(w.djmemc[0x2C / 4], 0x1234_5678);
        assert_eq!(w.read(0xE02D), Some(0x34));
        // Past the last register: nothing stored, zero read.
        assert!(w.write(0xE040, 0xFF));
        assert_eq!(w.read(0xE040), Some(0));
        assert!(w.write(0x1_8100, 0xAB));
        assert!(w.write(0x1_8101, 0xCD));
        assert_eq!(w.iosb[2], 0xABCD);
        assert_eq!(w.read(0x1_8101), Some(0xCD));
        assert_eq!(w.read(0x1_0000), None);
        assert!(!w.write(0x1_0000, 0));
    }
}
