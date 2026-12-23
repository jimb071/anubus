//! A Symbios (NCR, later LSI) 53C875 PCI SCSI controller: the operating
//! registers, the SCRIPTS processor that runs the driver's programs from
//! host memory or the chip's 4 KB SCRIPTS RAM, and a SCSI bus whose
//! targets are this crate's disks and CD-ROM drives ([`Ncr5380`]'s target
//! side, driven a whole command at a time through
//! [`Ncr5380::host_begin`]).
//!
//! PCI: vendor `1000`, device `000F`, class `010000`; BAR 0 256 bytes of
//! I/O (kept, not decoded), BAR 1 the 256-byte register window in memory
//! space, BAR 2 the SCRIPTS RAM (4 KB), INTA#. A Mac card adds its
//! expansion ROM (Open Firmware FCode with the Mac OS driver); without
//! one the Mac OS has nothing to drive the chip with.
//!
//! Registers (byte offsets; words little-endian): `SCNTL0`-`SCNTL3`
//! `00`-`03` (`SCNTL1` bit 3 asserts SCSI RST), `SCID` `04`, `SXFER`
//! `05`, `SDID` `06`, `GPREG` `07`, `SFBR` `08` (the first byte of the
//! last move in, and the data compares' operand), `SOCL` `09` (bit 3
//! ATN), `SSID` `0A`, `SBCL` `0B` (REQ, ACK, BSY, SEL, ATN, MSG, C/D,
//! I/O), `DSTAT` `0C` (read clears; bit 7 DMA FIFO empty, 5 bus fault, 4
//! abort, 3 single step, 2 SCRIPTS interrupt `INT`, 0 illegal
//! instruction), `SSTAT0`-`2` `0D`-`0F` (`SSTAT1` bits 2-0 the bus phase),
//! `DSA` `10`, `ISTAT` `14` (bit 7 ABRT, 6 SRST, 5 SIGP, 4 SEM, 3
//! connected, 2 INTF (write one to clear), 1 SIP, 0 DIP), `CTEST0`-`6`
//! `18`-`23` (`CTEST1` bits 7-4 each DMA FIFO lane empty, 3-0 full;
//! `CTEST2` reads `DACK` (bit 0) set and a copy of SIGP (bit 6), and the
//! read clears SIGP; `CTEST3` holds the revision in bits 7-4, and its CLF
//! (bit 2) empties the FIFO; `DFIFO` `20` counts the FIFO's bytes;
//! `CTEST6` `23` writes into and reads out of the FIFO lane `CTEST4`'s
//! FBL2-0 select, first in first out), `TEMP` `1C`, `DBC` `24` (24 bits)
//! with `DCMD` `27`,
//! `DNAD` `28`, `DSP` `2C` (writing its last byte starts SCRIPTS unless
//! `DMODE` bit 0, manual start, is set), `DSPS` `30`, `SCRATCHA` `34`,
//! `DMODE` `38`, `DIEN` `39`, `SBR` `3A`, `DCNTL` `3B` (bit 2 STD starts
//! SCRIPTS, bit 1 IRQD masks the interrupt pin), `ADDER` `3C`, `SIEN0`/`1`
//! `40`/`41`, `SIST0`/`1` `42`/`43` (read clears; `SIST0` bit 7 phase
//! mismatch, bit 1 SCSI reset; `SIST1` bit 2 selection timeout), `STIME0`
//! `48` (bits 3-0 the selection time-out period), `MACNTL`
//! `46` (bits 7-4 the chip type, 0111, fixed), `GPCNTL` `47`, `STEST4`
//! `52` (bit 5: the clock doubler locked), `SCRATCHB` `5C`, `SCRATCHC`-`J`
//! `60`-`7F`. After a reset the registers read as ATTO's Mac driver checks
//! them before it sets the bus up (`SCNTL0` `C0`, `SCID` 0, `DSTAT` DFE,
//! `SSTAT2` LDSC while the bus is free, `CTEST1` `F0`, `GPCNTL` `0F`; a
//! wrong one, or a FIFO that does not give its bytes back in order, and
//! the driver skips the bus). A byte load reads that register alone (the
//! side effects of the word's other bytes do not happen).
//!
//! SCRIPTS (each instruction two words, a memory move three; all
//! little-endian): block moves (`MOVE`/`CHMOV` with the phase in bits
//! 26-24; direct, indirect, or table indirect from `DSA` + a signed
//! offset, the table entry being count and address), I/O (`SELECT` with or
//! without ATN, direct or from a table at `DSA` whose bits 19-16 name the
//! target; `WAIT DISCONNECT`; `WAIT RESELECT`, which ends only by SIGP,
//! the bus never reselects; `SET`/`CLEAR` ATN, ACK, carry), read-modify-
//! write register operations (`MOVE reg op data TO SFBR`, `MOVE SFBR op
//! data TO reg`, `MOVE reg op data TO reg`; load, shift left, OR, XOR,
//! AND, shift right, add, add with carry), transfer control (`JUMP`,
//! `CALL`, `RETURN`, `INT`, `INTFLY`; relative addressing; the conditions
//! on the phase, on `SFBR` under a mask, on the carry, with WHEN/IF and
//! true/false), memory moves, and `LOAD`/`STORE` (absolute or
//! `DSA`-relative, 1 to 4 bytes). Addresses in the chip's own windows
//! (registers, SCRIPTS RAM) reach the chip; others reach guest RAM. A
//! register operation reads and writes the register as the host would
//! (`MOVE SSTAT1 TO SFBR` gives the phase, `MOVE CTEST2 TO SFBR` clears
//! SIGP).
//!
//! The bus: `SELECT` of a present target (IDs 0-7) connects; with ATN the
//! target asks for MESSAGE OUT (an extended message, SDTR or WDTR, gets
//! MESSAGE REJECT: transfers stay asynchronous and narrow), then COMMAND;
//! the command runs when its bytes are in, then DATA IN or DATA OUT,
//! STATUS and MESSAGE IN (COMMAND COMPLETE), after which the target leaves
//! the bus. ACK let go (`CLEAR ACK`) while ATN is raised sends the target
//! to MESSAGE OUT first, then on to where it was going. The disks answer
//! INQUIRY as a Quantum Fireball ([`crate::scsi::QUANTUM_FIREBALL`]), a
//! drive Drive Setup initializes. A move in another phase than the target's stops SCRIPTS with
//! a phase mismatch (`DBC` the bytes left, `DSP` past the move), as does a
//! move that wants more than the phase holds. There is no disconnection,
//! no reselection, and no synchronous or wide transfer. SCRIPTS run as
//! soon as they are started, up to [`STEP_BUDGET`] instructions at a time
//! (the rest when time passes), but what the bus does takes time, and
//! SCRIPTS wait for it: a `SELECT` for arbitration and selection
//! ([`SELECT_CYCLES`]), or for the selection timer when no target answers
//! (`STIME0`, [`selection_timeout_cycles`]; the time-out interrupt comes
//! then); a command for the target's work on it ([`COMMAND_CYCLES`]); a
//! data move for its bytes on the bus ([`transfer_cycles`]). So no
//! interrupt is up when the register write that started SCRIPTS returns.

use crate::pci::{PciCard, PciFunction};
use crate::scsi::{HostXfer, Ncr5380};

pub const VENDOR: u16 = 0x1000;
/// The 53C875 and the 53C875J.
pub const DEVICES: [u16; 2] = [0x000F, 0x008F];
pub const CLASS: u32 = 0x01_0000;
pub const REVISION: u8 = 0x04;
pub const REG_WINDOW: u32 = 0x100;
pub const SCRIPTS_RAM: u32 = 0x1000;
/// `MACNTL` bits 7-4: the chip type, 0111 for the 53C875 (drivers refuse
/// a part whose type they do not know).
pub const MACNTL_TYPE: u8 = 0x70;
/// Bytes each DMA FIFO lane holds (the 53C875's 536-byte FIFO in its
/// large mode is 8 lanes of 67; the drivers' tests stay far below).
pub const FIFO_DEPTH: usize = 64;
/// SCRIPTS instructions run at a time before the machine gets on.
pub const STEP_BUDGET: u32 = 20_000;

/// Device cycles (7.8336 MHz) the bus takes to move `bytes` in DATA IN or
/// DATA OUT: about 5 MB/s, the asynchronous narrow transfer the bus stays
/// at (SDTR and WDTR are rejected). SCRIPTS wait that long before they go
/// on to STATUS, so a command's completion, and its interrupt, come after
/// its data as on a real bus, not inside the register write that started
/// it.
pub fn transfer_cycles(bytes: u32) -> u32 {
    bytes.saturating_mul(8) / 5
}

/// Device cycles from the start of a `SELECT` until a target that is there
/// has answered (arbitration, then selection): 50 microseconds.
pub const SELECT_CYCLES: u32 = 392;

/// Device cycles a target takes over a command, from its last command byte
/// to its DATA or STATUS phase: half a millisecond, as the ATA drives take
/// ([`crate::ata::ATA_COMMAND_CYCLES`]).
pub const COMMAND_CYCLES: u32 = crate::ata::ATA_COMMAND_CYCLES;

/// Device cycles a `SELECT` waits for a target that is not there before the
/// selection time-out interrupt (`SIST1` STO): `STIME0` bits 3-0 choose
/// 100 microseconds doubled SEL - 1 times (1100, 204.8 ms, is what drivers
/// set). With the timer off (0) the real chip waits for ever; the model
/// takes the SCSI standard's 250 ms then.
pub fn selection_timeout_cycles(stime0: u8) -> u32 {
    match stime0 & 0x0F {
        0 => 1_958_400,
        sel => 783 << (sel - 1),
    }
}

/// Register offsets.
pub mod reg {
    pub const SCNTL0: usize = 0x00;
    pub const SCNTL1: usize = 0x01;
    pub const SCNTL3: usize = 0x03;
    pub const SCID: usize = 0x04;
    pub const SXFER: usize = 0x05;
    pub const SDID: usize = 0x06;
    pub const SFBR: usize = 0x08;
    pub const SOCL: usize = 0x09;
    pub const SBCL: usize = 0x0B;
    pub const DSTAT: usize = 0x0C;
    pub const SSTAT0: usize = 0x0D;
    pub const SSTAT1: usize = 0x0E;
    pub const SSTAT2: usize = 0x0F;
    pub const DSA: usize = 0x10;
    pub const ISTAT: usize = 0x14;
    pub const CTEST1: usize = 0x19;
    pub const CTEST2: usize = 0x1A;
    pub const CTEST3: usize = 0x1B;
    pub const TEMP: usize = 0x1C;
    pub const DFIFO: usize = 0x20;
    pub const CTEST4: usize = 0x21;
    pub const CTEST6: usize = 0x23;
    pub const DBC: usize = 0x24;
    pub const DCMD: usize = 0x27;
    pub const DNAD: usize = 0x28;
    pub const DSP: usize = 0x2C;
    pub const DSPS: usize = 0x30;
    pub const SCRATCHA: usize = 0x34;
    pub const DMODE: usize = 0x38;
    pub const DIEN: usize = 0x39;
    pub const DCNTL: usize = 0x3B;
    pub const SIEN0: usize = 0x40;
    pub const SIEN1: usize = 0x41;
    pub const SIST0: usize = 0x42;
    pub const SIST1: usize = 0x43;
    pub const MACNTL: usize = 0x46;
    pub const GPCNTL: usize = 0x47;
    pub const STIME0: usize = 0x48;
    pub const STEST4: usize = 0x52;
}

/// `DSTAT` bits.
pub mod dstat {
    pub const DFE: u8 = 0x80;
    pub const ABRT: u8 = 0x10;
    pub const SIR: u8 = 0x04;
    pub const IID: u8 = 0x01;
}

/// `ISTAT` bits.
pub mod istat {
    pub const ABRT: u8 = 0x80;
    pub const SRST: u8 = 0x40;
    pub const SIGP: u8 = 0x20;
    pub const CON: u8 = 0x08;
    pub const INTF: u8 = 0x04;
    pub const SIP: u8 = 0x02;
    pub const DIP: u8 = 0x01;
}

/// `SIST0`/`SIST1` bits.
pub mod sist {
    pub const MA: u8 = 0x80;
    pub const RST: u8 = 0x02;
    pub const STO: u8 = 0x04;
}

/// SCSI bus phases as the MSG, C/D and I/O lines give them.
pub mod phase {
    pub const DATA_OUT: u8 = 0;
    pub const DATA_IN: u8 = 1;
    pub const COMMAND: u8 = 2;
    pub const STATUS: u8 = 3;
    pub const MSG_OUT: u8 = 6;
    pub const MSG_IN: u8 = 7;
}

/// What the bus is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Bus {
    Free,
    /// A target is connected and asks for this phase.
    Phase(u8),
}

/// What SCRIPTS wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Wait {
    None,
    /// `WAIT RESELECT`: the alternate address to go to on SIGP.
    Reselect(u32),
}

fn cdb_len(op: u8) -> usize {
    match op >> 5 {
        0 => 6,
        1 | 2 => 10,
        5 => 12,
        _ => 6,
    }
}

fn sext24(v: u32) -> u32 {
    ((v << 8) as i32 >> 8) as u32
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Sym53c875 {
    cfg: PciFunction,
    regs: Vec<u8>,
    ram: Vec<u8>,
    /// The targets on the SCSI bus.
    pub targets: Ncr5380,
    running: bool,
    wait: Wait,
    /// Device cycles until the data just moved is across the bus; SCRIPTS
    /// wait until then ([`transfer_cycles`]).
    #[serde(default)]
    busy: u32,
    /// A `SELECT` of an absent target is waiting out the selection timer
    /// (`busy`); the time-out interrupt comes when it ends.
    #[serde(default)]
    selecting: bool,
    bus: Bus,
    /// The selected target.
    id: u8,
    msg_out: Vec<u8>,
    cdb: Vec<u8>,
    data_in: Vec<u8>,
    data_pos: usize,
    /// Bytes the target wants in DATA OUT, and those it has.
    out_len: usize,
    data_out: Vec<u8>,
    status: u8,
    msg_in: Vec<u8>,
    /// Where the bus goes once `msg_in` is taken.
    after_msg_in: Bus,
    /// Where the target goes once the messages it took because the
    /// initiator raised ATN are in (the phase it was heading for).
    #[serde(default = "Sym53c875::command_phase")]
    after_msg_out: Bus,
    carry: bool,
    dstat: u8,
    sist: [u8; 2],
    /// The DMA FIFO's four byte lanes as the host fills and empties them
    /// through `CTEST6` (SCRIPTS moves do not pass through it here).
    #[serde(default)]
    fifo: [std::collections::VecDeque<u8>; 4],
    /// Guest RAM written since the machine last looked.
    #[serde(skip)]
    pub wrote: Vec<(u32, u32)>,
    /// SCRIPTS instructions run, commands run (diagnostics).
    pub instructions: u64,
    pub commands: u64,
}

impl Default for Sym53c875 {
    fn default() -> Self {
        let mut c = Sym53c875 {
            cfg: Sym53c875::config_space(),
            regs: vec![0; REG_WINDOW as usize],
            ram: vec![0; SCRIPTS_RAM as usize],
            targets: Ncr5380::default(),
            running: false,
            wait: Wait::None,
            busy: 0,
            selecting: false,
            bus: Bus::Free,
            id: 0,
            msg_out: Vec::new(),
            cdb: Vec::new(),
            data_in: Vec::new(),
            data_pos: 0,
            out_len: 0,
            data_out: Vec::new(),
            status: 0,
            msg_in: Vec::new(),
            after_msg_in: Bus::Free,
            after_msg_out: Bus::Phase(phase::COMMAND),
            carry: false,
            dstat: 0,
            sist: [0; 2],
            fifo: Default::default(),
            wrote: Vec::new(),
            instructions: 0,
            commands: 0,
        };
        // Its disks answer as a drive Drive Setup supports, so the Mac OS
        // 9 CD's Drive Setup initializes a blank one (it puts Apple's SCSI
        // Manager 4.3 driver on it, which a disk on this bus needs).
        c.targets.disk_identity = Some(crate::scsi::QUANTUM_FIREBALL);
        c.chip_reset();
        c
    }
}

impl Sym53c875 {
    fn command_phase() -> Bus {
        Bus::Phase(phase::COMMAND)
    }

    fn config_space() -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICES[0], CLASS, REVISION);
        f.set_bar(0, 0x100, 0x01);
        f.set_bar(1, REG_WINDOW, 0x00);
        f.set_bar(2, SCRIPTS_RAM, 0x00);
        f.set_interrupt_pin(1);
        f
    }

    /// The registers' power-on values (the SCRIPTS RAM and the targets
    /// stay).
    fn chip_reset(&mut self) {
        // The power-on values the Mac driver's self-test compares (ATTO's
        // table: arbitration mode bits, GPIO pins all inputs, the chip type
        // 0111 in MACNTL, no SCSI ID until software sets one).
        self.regs.fill(0);
        self.regs[reg::SCNTL0] = 0xC0;
        self.regs[reg::CTEST3] = REVISION << 4;
        self.regs[reg::MACNTL] = MACNTL_TYPE;
        self.regs[reg::GPCNTL] = 0x0F;
        self.running = false;
        self.wait = Wait::None;
        self.busy = 0;
        self.selecting = false;
        self.bus = Bus::Free;
        self.dstat = 0;
        self.sist = [0; 2];
        self.carry = false;
        self.fifo.iter_mut().for_each(|l| l.clear());
    }

    /// The DMA FIFO lane `CTEST6` reaches: the one `CTEST4`'s FBL1-0 name
    /// while FBL2 is set (otherwise lane 0, as the drivers' tests leave it).
    fn fifo_lane(&self) -> usize {
        let c = self.regs[reg::CTEST4];
        if c & 0x04 != 0 {
            usize::from(c & 3)
        } else {
            0
        }
    }

    fn fifo_empty(&self) -> bool {
        self.fifo.iter().all(|l| l.is_empty())
    }

    fn reg32(&self, r: usize) -> u32 {
        u32::from_le_bytes([
            self.regs[r],
            self.regs[r + 1],
            self.regs[r + 2],
            self.regs[r + 3],
        ])
    }

    fn set_reg32(&mut self, r: usize, v: u32) {
        self.regs[r..r + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Whether SCRIPTS are running (or waiting).
    pub fn running(&self) -> bool {
        self.running
    }

    /// The bus phase the connected target asks for (`None`: bus free).
    pub fn bus_phase(&self) -> Option<u8> {
        match self.bus {
            Bus::Free => None,
            Bus::Phase(p) => Some(p),
        }
    }

    // ---- registers ----------------------------------------------------

    fn istat(&self) -> u8 {
        let mut v = self.regs[reg::ISTAT] & (istat::SIGP | 0x10 | istat::INTF);
        if self.bus != Bus::Free {
            v |= istat::CON;
        }
        if self.dstat & 0x7F != 0 {
            v |= istat::DIP;
        }
        if self.sist != [0, 0] {
            v |= istat::SIP;
        }
        v
    }

    /// A register byte as the host reads it, with its side effects.
    fn reg_read(&mut self, r: usize) -> u8 {
        match r {
            reg::DSTAT => {
                let v = self.dstat | if self.fifo_empty() { dstat::DFE } else { 0 };
                self.dstat = 0;
                v
            }
            reg::SSTAT0 => 0,
            // LDSC: the chip is not connected (it was last disconnected).
            reg::SSTAT2 => {
                if self.bus == Bus::Free {
                    0x02
                } else {
                    0
                }
            }
            reg::SSTAT1 => self.bus_phase().unwrap_or(0),
            reg::SBCL => match self.bus {
                // REQ, BSY and the phase lines.
                Bus::Phase(p) => 0xA0 | p,
                Bus::Free => 0,
            },
            reg::ISTAT => self.istat(),
            // DACK (bit 0) reads one while no DMA is under way; bit 6 is a
            // copy of SIGP, which the read clears.
            reg::CTEST2 => {
                let sigp = self.regs[reg::ISTAT] & istat::SIGP != 0;
                self.regs[reg::ISTAT] &= !istat::SIGP;
                0x01 | if sigp { 0x40 } else { 0 }
            }
            // The bytes in the FIFO (its byte offset counter, 7 bits).
            reg::DFIFO => (self.fifo.iter().map(|l| l.len()).sum::<usize>() & 0x7F) as u8,
            // Bits 7-4 each lane empty (FMT), 3-0 each lane full (FFL).
            reg::CTEST1 => (0..4).fold(0, |v, i| {
                let l = self.fifo[i].len();
                v | if l == 0 { 0x10 << i } else { 0 } | if l >= FIFO_DEPTH { 1 << i } else { 0 }
            }),
            reg::CTEST6 => {
                let lane = self.fifo_lane();
                self.fifo[lane].pop_front().unwrap_or(0)
            }
            reg::SIST0 | reg::SIST1 => {
                let i = r - reg::SIST0;
                std::mem::take(&mut self.sist[i])
            }
            reg::STEST4 => 0x20,
            _ => self.regs[r],
        }
    }

    /// A register byte as the host writes it.
    fn write_byte(&mut self, r: usize, v: u8, ram: &mut [u8]) {
        match r {
            reg::ISTAT => {
                if v & istat::SRST != 0 {
                    self.chip_reset();
                    return;
                }
                if v & istat::INTF != 0 {
                    self.regs[reg::ISTAT] &= !istat::INTF;
                }
                self.regs[reg::ISTAT] =
                    (self.regs[reg::ISTAT] & istat::INTF) | (v & (istat::SIGP | 0x10));
                if v & istat::ABRT != 0 && self.running {
                    self.running = false;
                    self.dstat |= dstat::ABRT;
                    if std::mem::take(&mut self.selecting) {
                        self.busy = 0;
                    }
                }
                if v & istat::SIGP != 0 {
                    if let Wait::Reselect(alt) = self.wait {
                        self.wait = Wait::None;
                        self.set_reg32(reg::DSP, alt);
                        self.run(ram);
                    }
                }
            }
            reg::DSTAT | reg::SSTAT0 | reg::SSTAT1 | reg::SSTAT2 | reg::SIST0 | reg::SIST1 => {}
            reg::SCNTL1 => {
                self.regs[r] = v;
                if v & 0x08 != 0 {
                    // SCSI RST: every target lets go; the chip sees the reset.
                    self.bus = Bus::Free;
                    self.sist[0] |= sist::RST;
                }
            }
            // The chip type (bits 7-4) is fixed.
            reg::MACNTL => self.regs[r] = MACNTL_TYPE | (v & 0x0F),
            reg::CTEST3 => {
                // CLF (bit 2) clears the DMA FIFO; it and FLF (bit 3) read
                // back clear.
                if v & 0x04 != 0 {
                    self.fifo.iter_mut().for_each(|l| l.clear());
                }
                self.regs[r] = (REVISION << 4) | (v & 0x0F & !0x0C);
            }
            reg::CTEST6 => {
                let lane = self.fifo_lane();
                if self.fifo[lane].len() < FIFO_DEPTH {
                    self.fifo[lane].push_back(v);
                }
            }
            reg::DCNTL => {
                self.regs[r] = v & !0x04;
                if v & 0x04 != 0 && !self.running {
                    self.start(ram);
                }
            }
            _ => self.regs[r] = v,
        }
    }

    // ---- memory as SCRIPTS see it ---------------------------------------

    fn window(&self, n: usize) -> Option<(u32, u32)> {
        self.cfg.memory_window(n)
    }

    fn mem8(&mut self, a: u32, ram: &[u8]) -> u8 {
        if let Some((base, _)) = self.window(2).filter(|(b, s)| a.wrapping_sub(*b) < *s) {
            return self.ram[(a - base) as usize];
        }
        if let Some((base, _)) = self.window(1).filter(|(b, s)| a.wrapping_sub(*b) < *s) {
            return self.regs[(a - base) as usize];
        }
        ram.get(a as usize).copied().unwrap_or(0xFF)
    }

    fn set_mem8(&mut self, a: u32, v: u8, ram: &mut [u8]) {
        if let Some((base, _)) = self.window(2).filter(|(b, s)| a.wrapping_sub(*b) < *s) {
            self.ram[(a - base) as usize] = v;
            return;
        }
        if let Some((base, _)) = self.window(1).filter(|(b, s)| a.wrapping_sub(*b) < *s) {
            self.regs[(a - base) as usize] = v;
            return;
        }
        if let Some(b) = ram.get_mut(a as usize) {
            *b = v;
            match self.wrote.last_mut() {
                Some((_, hi)) if *hi == a => *hi = a + 1,
                _ => self.wrote.push((a, a + 1)),
            }
        }
    }

    fn mem32(&mut self, a: u32, ram: &[u8]) -> u32 {
        u32::from_le_bytes([
            self.mem8(a, ram),
            self.mem8(a.wrapping_add(1), ram),
            self.mem8(a.wrapping_add(2), ram),
            self.mem8(a.wrapping_add(3), ram),
        ])
    }

    // ---- SCRIPTS --------------------------------------------------------

    fn start(&mut self, ram: &mut [u8]) {
        self.running = true;
        self.wait = Wait::None;
        self.run(ram);
    }

    fn stop(&mut self, dstat_bits: u8) {
        self.dstat |= dstat_bits;
        self.running = false;
    }

    fn scsi_interrupt(&mut self, i: usize, bits: u8) {
        self.sist[i] |= bits;
        self.running = false;
    }

    /// Run SCRIPTS until they stop or wait, or for [`STEP_BUDGET`]
    /// instructions.
    fn run(&mut self, ram: &mut [u8]) {
        for _ in 0..STEP_BUDGET {
            if !self.running || self.wait != Wait::None || self.busy > 0 {
                return;
            }
            self.step(ram);
        }
    }

    fn step(&mut self, ram: &mut [u8]) {
        self.instructions += 1;
        let dsp = self.reg32(reg::DSP);
        let w0 = self.mem32(dsp, ram);
        let w1 = self.mem32(dsp.wrapping_add(4), ram);
        let dcmd = (w0 >> 24) as u8;
        self.set_reg32(reg::DBC, w0);
        self.set_reg32(reg::DSP, dsp.wrapping_add(8));
        self.set_reg32(reg::DSPS, w1);
        match dcmd >> 6 {
            0 => self.block_move(w0, w1, ram),
            1 => match (dcmd >> 3) & 7 {
                0..=4 => self.io(w0, w1, ram),
                _ => self.read_modify_write(w0, ram),
            },
            2 => self.transfer_control(w0, w1),
            _ if dcmd & 0xFE == 0xC0 => {
                let w2 = self.mem32(dsp.wrapping_add(8), ram);
                self.set_reg32(reg::DSP, dsp.wrapping_add(12));
                for k in 0..w0 & 0xFF_FFFF {
                    let b = self.mem8(w1.wrapping_add(k), ram);
                    self.set_mem8(w2.wrapping_add(k), b, ram);
                }
                self.set_reg32(reg::DBC, w0 & 0xFF00_0000);
            }
            _ if dcmd & 0xE0 == 0xE0 => self.load_store(w0, w1, ram),
            _ => self.stop(dstat::IID),
        }
    }

    fn block_move(&mut self, w0: u32, w1: u32, ram: &mut [u8]) {
        let want = (w0 >> 24) as u8 & 7;
        let (mut count, mut addr) = (w0 & 0xFF_FFFF, w1);
        if w0 & 0x1000_0000 != 0 {
            // Table indirect: count and address at DSA + offset.
            let e = self.reg32(reg::DSA).wrapping_add(sext24(w1));
            count = self.mem32(e, ram) & 0xFF_FFFF;
            addr = self.mem32(e.wrapping_add(4), ram);
        } else if w0 & 0x2000_0000 != 0 {
            addr = self.mem32(w1, ram);
        }
        let Bus::Phase(p) = self.bus else {
            // Nothing to wait for: a target that left the bus never asks.
            self.scsi_interrupt(0, sist::MA);
            return;
        };
        if p != want {
            self.set_reg32(reg::DNAD, addr);
            self.regs[reg::DBC..reg::DBC + 3].copy_from_slice(&count.to_le_bytes()[..3]);
            self.scsi_interrupt(0, sist::MA);
            return;
        }
        let mut done = 0u32;
        let mut first = None;
        while done < count {
            let a = addr.wrapping_add(done);
            match self.bus {
                Bus::Phase(phase::MSG_OUT) if p == phase::MSG_OUT => {
                    let b = self.mem8(a, ram);
                    self.msg_out.push(b);
                }
                Bus::Phase(phase::COMMAND) if p == phase::COMMAND => {
                    let b = self.mem8(a, ram);
                    self.cdb.push(b);
                    if self.cdb.len() >= cdb_len(self.cdb[0]) {
                        done += 1;
                        self.run_command();
                        continue;
                    }
                }
                Bus::Phase(phase::DATA_OUT) if p == phase::DATA_OUT => {
                    let b = self.mem8(a, ram);
                    self.data_out.push(b);
                    if self.data_out.len() >= self.out_len {
                        done += 1;
                        let data = std::mem::take(&mut self.data_out);
                        self.targets.host_supply(&data);
                        self.status = self.targets.host_status();
                        self.bus = Bus::Phase(phase::STATUS);
                        continue;
                    }
                }
                Bus::Phase(phase::DATA_IN) if p == phase::DATA_IN => {
                    let b = self.data_in[self.data_pos];
                    self.data_pos += 1;
                    first.get_or_insert(b);
                    self.set_mem8(a, b, ram);
                    if self.data_pos >= self.data_in.len() {
                        done += 1;
                        self.status = self.targets.host_status();
                        self.bus = Bus::Phase(phase::STATUS);
                        continue;
                    }
                }
                Bus::Phase(phase::STATUS) if p == phase::STATUS => {
                    first.get_or_insert(self.status);
                    self.set_mem8(a, self.status, ram);
                    done += 1;
                    self.msg_in = vec![0x00];
                    self.after_msg_in = Bus::Free;
                    self.bus = Bus::Phase(phase::MSG_IN);
                    continue;
                }
                Bus::Phase(phase::MSG_IN) if p == phase::MSG_IN => {
                    let b = self.msg_in.remove(0);
                    first.get_or_insert(b);
                    self.set_mem8(a, b, ram);
                    if self.msg_in.is_empty() {
                        done += 1;
                        self.bus = self.after_msg_in;
                        continue;
                    }
                }
                // The target went on to another phase (or left).
                _ => break,
            }
            done += 1;
        }
        if p == phase::MSG_OUT && done == count {
            self.message_out_done();
        }
        if let Some(b) = first {
            self.regs[reg::SFBR] = b;
        }
        if matches!(p, phase::DATA_IN | phase::DATA_OUT) {
            self.busy = self.busy.saturating_add(transfer_cycles(done));
        }
        let left = count - done;
        self.set_reg32(reg::DNAD, addr.wrapping_add(done));
        self.regs[reg::DBC..reg::DBC + 3].copy_from_slice(&left.to_le_bytes()[..3]);
        if left > 0 {
            self.scsi_interrupt(0, sist::MA);
        }
    }

    /// The initiator's messages are in (ATN dropped with the last byte).
    fn message_out_done(&mut self) {
        let msgs = std::mem::take(&mut self.msg_out);
        self.regs[reg::SOCL] &= !0x08;
        if msgs.contains(&0x01) {
            // An extended message (SDTR, WDTR): rejected, so asynchronous
            // and narrow it stays.
            self.msg_in = vec![0x07];
            self.after_msg_in = Bus::Phase(phase::COMMAND);
            self.bus = Bus::Phase(phase::MSG_IN);
        } else if msgs.iter().any(|&m| m == 0x06 || m == 0x0C) {
            // ABORT, BUS DEVICE RESET: the target leaves the bus.
            self.bus = Bus::Free;
        } else {
            self.bus = std::mem::replace(&mut self.after_msg_out, Sym53c875::command_phase());
        }
    }

    fn run_command(&mut self) {
        let cdb = std::mem::take(&mut self.cdb);
        self.commands += 1;
        // The target works on the command before it asks for the next
        // phase.
        self.busy = self.busy.saturating_add(COMMAND_CYCLES);
        match self.targets.host_begin(self.id, &cdb) {
            Some(HostXfer::In(data)) if !data.is_empty() => {
                self.data_in = data;
                self.data_pos = 0;
                self.bus = Bus::Phase(phase::DATA_IN);
            }
            Some(HostXfer::Out(n)) if n > 0 => {
                self.out_len = n;
                self.data_out.clear();
                self.bus = Bus::Phase(phase::DATA_OUT);
            }
            Some(_) => {
                self.status = self.targets.host_status();
                self.bus = Bus::Phase(phase::STATUS);
            }
            None => self.bus = Bus::Free,
        }
    }

    fn io(&mut self, w0: u32, w1: u32, ram: &[u8]) {
        let op = (w0 >> 27) & 7;
        let alt = if w0 & 0x0400_0000 != 0 {
            self.reg32(reg::DSP).wrapping_add(sext24(w1))
        } else {
            w1
        };
        match op {
            0 => {
                // SELECT (with ATN when bit 24 is set).
                let id = if w0 & 0x0200_0000 != 0 {
                    let e = self.reg32(reg::DSA).wrapping_add(sext24(w0));
                    // The table: SCNTL3, the ID, SXFER (bits 31-24, 19-16,
                    // 15-8), as the drivers write it.
                    let v = self.mem32(e, ram);
                    self.regs[reg::SCNTL3] = (v >> 24) as u8;
                    self.regs[reg::SXFER] = (v >> 8) as u8;
                    ((v >> 16) & 0xF) as u8
                } else {
                    ((w0 >> 16) & 0xF) as u8
                };
                self.regs[reg::SDID] = id;
                if self.bus != Bus::Free {
                    // Already connected (reselected): go to the alternate.
                    self.set_reg32(reg::DSP, alt);
                    return;
                }
                if id > 7 || !self.targets.has_target(id) {
                    // Nobody answers: the selection timer runs out, and
                    // only then does the chip interrupt (`advance`).
                    self.selecting = true;
                    self.busy = selection_timeout_cycles(self.regs[reg::STIME0]);
                    return;
                }
                self.busy = self.busy.saturating_add(SELECT_CYCLES);
                self.id = id;
                self.msg_out.clear();
                self.cdb.clear();
                self.after_msg_out = Sym53c875::command_phase();
                self.bus = Bus::Phase(if w0 & 0x0100_0000 != 0 {
                    self.regs[reg::SOCL] |= 0x08;
                    phase::MSG_OUT
                } else {
                    phase::COMMAND
                });
            }
            1 => {
                // WAIT DISCONNECT: the target has let go after its last
                // message (or is told to now).
                self.bus = Bus::Free;
            }
            2 => {
                // WAIT RESELECT: no target ever reselects; SIGP ends it.
                if self.regs[reg::ISTAT] & istat::SIGP != 0 {
                    self.set_reg32(reg::DSP, alt);
                } else {
                    self.wait = Wait::Reselect(alt);
                }
            }
            3 | 4 => {
                let set = op == 3;
                if w0 & 0x08 != 0 {
                    if set {
                        self.regs[reg::SOCL] |= 0x08;
                    } else {
                        self.regs[reg::SOCL] &= !0x08;
                    }
                }
                if w0 & 0x400 != 0 {
                    self.carry = set;
                }
                // ACK let go with ATN raised: the target takes the
                // initiator's messages before going on.
                if !set && w0 & 0x40 != 0 && self.regs[reg::SOCL] & 0x08 != 0 {
                    if let Bus::Phase(p) = self.bus {
                        if p != phase::MSG_OUT {
                            self.after_msg_out = self.bus;
                            self.bus = Bus::Phase(phase::MSG_OUT);
                        }
                    }
                }
            }
            _ => self.stop(dstat::IID),
        }
    }

    fn read_modify_write(&mut self, w0: u32, ram: &mut [u8]) {
        let kind = (w0 >> 27) & 7;
        let op = (w0 >> 24) & 7;
        let r = (((w0 >> 16) & 0x7F) | (w0 & 0x80)) as usize % REG_WINDOW as usize;
        let data = if w0 & 0x80_0000 != 0 {
            self.regs[reg::SFBR]
        } else {
            (w0 >> 8) as u8
        };
        // A register read here is a read as the host would make it: the
        // computed bits (SSTAT1's phase, ...) and side effects (CTEST2
        // clears SIGP) apply.
        let src = match kind {
            5 => self.regs[reg::SFBR],
            _ => self.reg_read(r),
        };
        let (v, carry) = match op {
            0 => (data, self.carry),
            1 => (src << 1 | u8::from(self.carry), src & 0x80 != 0),
            2 => (src | data, self.carry),
            3 => (src ^ data, self.carry),
            4 => (src & data, self.carry),
            5 => (src >> 1 | u8::from(self.carry) << 7, src & 1 != 0),
            6 => {
                let s = u16::from(src) + u16::from(data);
                (s as u8, s > 0xFF)
            }
            _ => {
                let s = u16::from(src) + u16::from(data) + u16::from(self.carry);
                (s as u8, s > 0xFF)
            }
        };
        self.carry = carry;
        match kind {
            6 => self.regs[reg::SFBR] = v,
            _ if (reg::DSP..reg::DSP + 4).contains(&r) => self.regs[r] = v,
            _ => self.write_byte(r, v, ram),
        }
    }

    fn transfer_control(&mut self, w0: u32, w1: u32) {
        let op = (w0 >> 27) & 7;
        let mut cond = true;
        if w0 & 0x0002_0000 != 0 {
            let want = (w0 >> 24) as u8 & 7;
            cond &= self.bus == Bus::Phase(want);
        }
        if w0 & 0x0004_0000 != 0 {
            let mask = (w0 >> 8) as u8;
            cond &= self.regs[reg::SFBR] & !mask == (w0 as u8) & !mask;
        }
        if w0 & 0x0020_0000 != 0 {
            cond &= self.carry;
        }
        let take = cond == (w0 & 0x0008_0000 != 0);
        let target = if w0 & 0x0080_0000 != 0 {
            self.reg32(reg::DSP).wrapping_add(sext24(w1))
        } else {
            w1
        };
        match op {
            0 if take => self.set_reg32(reg::DSP, target),
            1 if take => {
                let ret = self.reg32(reg::DSP);
                self.set_reg32(reg::TEMP, ret);
                self.set_reg32(reg::DSP, target);
            }
            2 if take => {
                let ret = self.reg32(reg::TEMP);
                self.set_reg32(reg::DSP, ret);
            }
            3 if take => {
                if w0 & 0x0010_0000 != 0 {
                    // INTFLY: flag it and run on.
                    self.regs[reg::ISTAT] |= istat::INTF;
                } else {
                    self.set_reg32(reg::DSPS, w1);
                    self.stop(dstat::SIR);
                }
            }
            0..=3 => {}
            _ => self.stop(dstat::IID),
        }
    }

    fn load_store(&mut self, w0: u32, w1: u32, ram: &mut [u8]) {
        let n = (w0 & 7).clamp(1, 4);
        let r = ((w0 >> 16) & 0x7F) as usize;
        let addr = if w0 & 0x1000_0000 != 0 {
            self.reg32(reg::DSA).wrapping_add(sext24(w1))
        } else {
            w1
        };
        for k in 0..n {
            let i = (r + k as usize) % REG_WINDOW as usize;
            let a = addr.wrapping_add(k);
            if w0 & 0x0100_0000 != 0 {
                self.regs[i] = self.mem8(a, ram);
            } else {
                let v = self.regs[i];
                self.set_mem8(a, v, ram);
            }
        }
    }
}

impl PciCard for Sym53c875 {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn read(&mut self, bar: usize, off: u32) -> u32 {
        let off = off as usize;
        match bar {
            1 => {
                let r = off % REG_WINDOW as usize;
                // A word read takes all four bytes (with their side
                // effects, as four byte reads would).
                u32::from_le_bytes([
                    self.reg_read(r),
                    self.reg_read(r + 1),
                    self.reg_read(r + 2),
                    self.reg_read(r + 3),
                ])
            }
            2 => {
                let i = off % SCRIPTS_RAM as usize;
                u32::from_le_bytes([
                    self.ram[i],
                    self.ram[i + 1],
                    self.ram[i + 2],
                    self.ram[i + 3],
                ])
            }
            _ => 0,
        }
    }

    fn read_byte(&mut self, bar: usize, off: u32) -> u8 {
        match bar {
            1 => self.reg_read(off as usize % REG_WINDOW as usize),
            2 => self.ram[off as usize % SCRIPTS_RAM as usize],
            _ => 0,
        }
    }

    fn write(&mut self, bar: usize, off: u32, le: u32, mask: u32, ram: &mut [u8]) {
        let off = off as usize;
        match bar {
            1 => {
                let r = off % REG_WINDOW as usize;
                let mut start = false;
                for k in 0..4 {
                    if mask >> (8 * k) & 0xFF == 0 {
                        continue;
                    }
                    let i = r + k;
                    let v = (le >> (8 * k)) as u8;
                    if (reg::DSP..reg::DSP + 4).contains(&i) {
                        self.regs[i] = v;
                        // Writing DSP's last byte starts SCRIPTS (unless in
                        // manual start mode).
                        start |= i == reg::DSP + 3 && self.regs[reg::DMODE] & 1 == 0;
                    } else {
                        self.write_byte(i, v, ram);
                    }
                }
                if start {
                    self.start(ram);
                }
            }
            2 => {
                let i = off % SCRIPTS_RAM as usize;
                for k in 0..4 {
                    if mask >> (8 * k) & 0xFF != 0 {
                        self.ram[i + k] = (le >> (8 * k)) as u8;
                    }
                }
            }
            _ => {}
        }
    }

    fn advance(&mut self, mut cycles: u32, ram: &mut [u8]) {
        // Time left over when one wait ends counts towards the next (a
        // selection, then the command, then its data).
        loop {
            let step = cycles.min(self.busy);
            self.busy -= step;
            cycles -= step;
            if self.busy > 0 {
                return;
            }
            if std::mem::take(&mut self.selecting) && self.running {
                self.scsi_interrupt(1, sist::STO);
            }
            if self.running && self.wait == Wait::None {
                self.run(ram);
            }
            if cycles == 0 || self.busy == 0 {
                return;
            }
        }
    }

    fn irq(&self) -> bool {
        if self.regs[reg::DCNTL] & 0x02 != 0 {
            return false;
        }
        self.dstat & self.regs[reg::DIEN] & 0x7F != 0
            || self.sist[0] & self.regs[reg::SIEN0] != 0
            || self.sist[1] & self.regs[reg::SIEN1] != 0
            || self.regs[reg::ISTAT] & istat::INTF != 0
    }

    fn reset(&mut self) {
        self.cfg = Sym53c875::config_space();
        self.chip_reset();
        self.ram.fill(0);
    }

    fn take_writes(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.wrote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: u32 = 0x1000;

    /// SCRIPTS words (little-endian) into `ram` at `at`.
    fn put(ram: &mut [u8], at: u32, words: &[u32]) {
        for (k, w) in words.iter().enumerate() {
            let i = at as usize + 4 * k;
            ram[i..i + 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn word(ram: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([ram[at], ram[at + 1], ram[at + 2], ram[at + 3]])
    }

    /// A controller with a 1 MB disk at ID 0 whose block n is filled with n.
    fn card() -> Sym53c875 {
        let mut c = Sym53c875::default();
        let disk: Vec<u8> = (0..2048u32).flat_map(|b| [b as u8; 512]).collect();
        c.targets.attach_disk(0, disk);
        c
    }

    fn reg8(c: &mut Sym53c875, r: usize) -> u8 {
        PciCard::read_byte(c, 1, r as u32)
    }

    fn set8(c: &mut Sym53c875, r: usize, v: u8, ram: &mut [u8]) {
        c.write(
            1,
            (r & !3) as u32,
            u32::from(v) << (8 * (r & 3)),
            0xFF << (8 * (r & 3)),
            ram,
        );
    }

    fn start(c: &mut Sym53c875, at: u32, ram: &mut [u8]) {
        c.write(1, reg::DSP as u32, at, !0, ram);
    }

    /// Let time pass until SCRIPTS stop (an interrupt, or their end).
    fn finish(c: &mut Sym53c875, ram: &mut [u8]) {
        for _ in 0..100_000 {
            if !c.running() {
                return;
            }
            c.advance(64, ram);
        }
        panic!("SCRIPTS still running");
    }

    /// SELECT ATN, IDENTIFY, a command, its data in, status, message in,
    /// CLEAR ACK, WAIT DISCONNECT, INT 0x1234.
    fn command_script(ram: &mut [u8], cdb: &[u8], data_len: u32) {
        ram[0x2000] = 0x80;
        ram[0x2010..0x2010 + cdb.len()].copy_from_slice(cdb);
        put(
            ram,
            SCRIPT,
            &[
                0x4100_0000,
                0,
                0x0E00_0001,
                0x2000,
                0x0A00_0000 | cdb.len() as u32,
                0x2010,
                0x0900_0000 | data_len,
                0x3000,
                0x0B00_0001,
                0x2020,
                0x0F00_0001,
                0x2021,
                0x6000_0040,
                0,
                0x4800_0000,
                0,
                0x9808_0000,
                0x1234,
            ],
        );
    }

    #[test]
    fn scripts_run_an_inquiry_and_a_read_from_a_disk() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        set8(&mut c, reg::DIEN, dstat::SIR, &mut ram);
        command_script(&mut ram, &[0x12, 0, 0, 0, 36, 0], 36);
        start(&mut c, SCRIPT, &mut ram);
        // The target is selected, works on the command, and the data
        // crosses the bus: no status and no interrupt until that time has
        // passed.
        assert!(c.running(), "selecting");
        assert!(!c.irq());
        c.advance(SELECT_CYCLES + COMMAND_CYCLES, &mut ram);
        assert!(c.running(), "the data is still on the bus");
        assert!(!c.irq());
        c.advance(transfer_cycles(36) - 1, &mut ram);
        assert!(c.running() && !c.irq());
        c.advance(1, &mut ram);
        assert!(!c.running());
        assert!(c.irq(), "INT with SIR enabled");
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::DIP, istat::DIP);
        assert_eq!(reg8(&mut c, reg::DSTAT), dstat::DFE | dstat::SIR);
        assert!(!c.irq(), "reading DSTAT cleared it");
        assert_eq!(c.read(1, reg::DSPS as u32), 0x1234);
        assert_eq!(c.read(1, reg::DSP as u32), SCRIPT + 0x48);
        assert_eq!(ram[0x3000] & 0x1F, 0, "a direct-access device");
        assert_eq!((ram[0x2020], ram[0x2021]), (0, 0), "GOOD, COMMAND COMPLETE");
        assert_eq!(c.bus_phase(), None, "the target left the bus");
        assert_eq!(reg8(&mut c, reg::SFBR), 0, "the message's byte");
        // READ(10) of block 5, one block.
        let mut ram2 = vec![0u8; 0x10000];
        command_script(&mut ram2, &[0x28, 0, 0, 0, 0, 5, 0, 0, 1, 0], 512);
        start(&mut c, SCRIPT, &mut ram2);
        finish(&mut c, &mut ram2);
        assert!(ram2[0x3000..0x3200].iter().all(|&b| b == 5));
        assert_eq!(c.commands, 2);
        assert!(c
            .take_writes()
            .iter()
            .any(|&(lo, hi)| lo <= 0x3000 && hi >= 0x3200));
    }

    #[test]
    fn a_write_goes_to_the_disk() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        command_script(&mut ram, &[0x2A, 0, 0, 0, 0, 9, 0, 0, 1, 0], 512);
        // DATA OUT instead of DATA IN.
        put(&mut ram, SCRIPT + 0x18, &[0x0800_0200, 0x3000]);
        ram[0x3000..0x3200].fill(0xA5);
        ram[0x2020] = 0xFF;
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(ram[0x2020], 0, "GOOD");
        let disk = c.targets.disk_at(0).expect("the disk");
        assert!(disk[9 * 512..10 * 512].iter().all(|&b| b == 0xA5));
    }

    #[test]
    fn an_absent_target_times_out_and_a_wrong_phase_stops_the_move() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        set8(&mut c, reg::SIEN1, sist::STO, &mut ram);
        put(&mut ram, SCRIPT, &[0x4105_0000, 0]);
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert!(c.irq());
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::SIP, istat::SIP);
        assert_eq!(reg8(&mut c, reg::SIST1), sist::STO);
        assert!(!c.irq());
        // Selected with ATN, the target asks for MESSAGE OUT; a COMMAND
        // move of 6 bytes stops with all 6 left.
        set8(&mut c, reg::SIEN0, sist::MA, &mut ram);
        put(&mut ram, SCRIPT, &[0x4100_0000, 0, 0x0A00_0006, 0x2010]);
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert!(c.irq());
        assert_eq!(reg8(&mut c, reg::SIST0), sist::MA);
        assert_eq!(c.read(1, reg::DBC as u32) & 0xFF_FFFF, 6);
        assert_eq!(c.read(1, reg::DSP as u32), SCRIPT + 16);
        assert_eq!(reg8(&mut c, reg::SSTAT1) & 7, phase::MSG_OUT);
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::CON, istat::CON);
    }

    /// Nothing a command does reaches the driver inside the register write
    /// that starts it. ATTO's driver starts a command from task level with
    /// interrupts on (`SIGP`, or a write of `DSP`) and goes on with its own
    /// bookkeeping; a selection time-out or a command without data that
    /// was already complete, with its interrupt up, when that write
    /// returned stopped Mac OS 9.2.2 at start-up for some timings (the
    /// interrupt was taken before the driver had finished starting the
    /// request). Here: the time-out comes after the selection timer
    /// (`STIME0`), a command's status after selection and the target's
    /// time over it, and the data of a read is in memory before the
    /// interrupt, not at the start.
    #[test]
    fn nothing_completes_inside_the_write_that_starts_it() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        set8(&mut c, reg::SIEN1, sist::STO, &mut ram);
        set8(&mut c, reg::DIEN, dstat::SIR, &mut ram);
        // SELECT of ID 5 (nobody), started by SIGP out of WAIT RESELECT as
        // the driver does, with the 204.8 ms selection timer it sets.
        set8(&mut c, reg::STIME0, 0x0C, &mut ram);
        put(&mut ram, SCRIPT, &[0x5000_0000, 0x1100]);
        put(&mut ram, 0x1100, &[0x4105_0000, 0]);
        start(&mut c, SCRIPT, &mut ram);
        set8(&mut c, reg::ISTAT, istat::SIGP, &mut ram);
        assert!(c.running(), "selecting");
        assert!(!c.irq(), "no interrupt inside the write");
        assert_eq!(reg8(&mut c, reg::ISTAT) & (istat::SIP | istat::DIP), 0);
        let timeout = selection_timeout_cycles(0x0C);
        assert_eq!(timeout, 783 << 11, "204.8 ms");
        c.advance(timeout - 1, &mut ram);
        assert!(c.running() && !c.irq());
        c.advance(1, &mut ram);
        assert!(!c.running());
        assert!(c.irq());
        assert_eq!(reg8(&mut c, reg::SIST1), sist::STO);
        assert_eq!(c.bus_phase(), None);
        // TEST UNIT READY: no data, and still no status in memory and no
        // interrupt until the target is selected and has done the command.
        command_script(&mut ram, &[0, 0, 0, 0, 0, 0], 0);
        // No DATA IN move: straight on to STATUS.
        put(&mut ram, SCRIPT + 0x18, &[0x8008_0000, SCRIPT + 0x20]);
        ram[0x2020] = 0xFF;
        start(&mut c, SCRIPT, &mut ram);
        assert!(c.running() && !c.irq());
        c.advance(SELECT_CYCLES + COMMAND_CYCLES - 1, &mut ram);
        assert!(c.running() && !c.irq());
        assert_eq!(ram[0x2020], 0xFF, "no status yet");
        c.advance(1, &mut ram);
        assert!(!c.running());
        assert_eq!(ram[0x2020], 0, "GOOD");
        assert!(c.irq());
        assert_eq!(reg8(&mut c, reg::DSTAT) & dstat::SIR, dstat::SIR);
        // READ(10) of block 7: the block is in memory once the target has
        // done the command, while the chip is still busy and silent; the
        // interrupt follows the data.
        command_script(&mut ram, &[0x28, 0, 0, 0, 0, 7, 0, 0, 1, 0], 512);
        start(&mut c, SCRIPT, &mut ram);
        c.advance(SELECT_CYCLES + COMMAND_CYCLES - 1, &mut ram);
        assert!(ram[0x3000..0x3200].iter().all(|&b| b == 0), "not yet read");
        c.advance(1, &mut ram);
        assert!(ram[0x3000..0x3200].iter().all(|&b| b == 7), "in memory");
        assert!(c.running() && !c.irq(), "before the interrupt");
        c.advance(transfer_cycles(512), &mut ram);
        assert!(!c.running() && c.irq());
        // An abort ends a selection that is still waiting.
        put(&mut ram, SCRIPT, &[0x4105_0000, 0]);
        start(&mut c, SCRIPT, &mut ram);
        reg8(&mut c, reg::DSTAT);
        set8(&mut c, reg::ISTAT, istat::ABRT, &mut ram);
        set8(&mut c, reg::ISTAT, 0, &mut ram);
        c.advance(timeout, &mut ram);
        assert_eq!(reg8(&mut c, reg::SIST1), 0, "no time-out after the abort");
        assert_eq!(reg8(&mut c, reg::DSTAT) & dstat::ABRT, dstat::ABRT);
    }

    #[test]
    fn a_synchronous_transfer_request_is_rejected() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        ram[0x2000..0x2006].copy_from_slice(&[0x80, 0x01, 0x03, 0x01, 0x19, 0x0F]);
        put(
            &mut ram,
            SCRIPT,
            &[
                0x4100_0000,
                0,
                0x0E00_0006,
                0x2000,
                0x0F00_0001,
                0x2021,
                0x9808_0000,
                1,
            ],
        );
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(ram[0x2021], 0x07, "MESSAGE REJECT");
        assert_eq!(c.bus_phase(), Some(phase::COMMAND));
    }

    #[test]
    fn wait_reselect_ends_with_sigp() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        put(&mut ram, SCRIPT, &[0x5000_0000, 0x1100]);
        put(&mut ram, 0x1100, &[0x9808_0000, 0x77]);
        start(&mut c, SCRIPT, &mut ram);
        assert!(c.running(), "waiting");
        c.advance(1000, &mut ram);
        assert!(c.running());
        set8(&mut c, reg::ISTAT, istat::SIGP, &mut ram);
        assert!(!c.running());
        assert_eq!(c.read(1, reg::DSPS as u32), 0x77);
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::SIGP, istat::SIGP);
        reg8(&mut c, reg::CTEST2);
        assert_eq!(
            reg8(&mut c, reg::ISTAT) & istat::SIGP,
            0,
            "CTEST2 cleared it"
        );
    }

    #[test]
    fn registers_memory_moves_calls_and_conditions() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        ram[0x2000..0x2004].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        // A table at DSA 0x2100 + 8: count 4, address 0x2000.
        put(&mut ram, 0x2108, &[4, 0x2000]);
        put(
            &mut ram,
            SCRIPT,
            &[
                // LOAD SCRATCHA, 4, FROM 0x2000.
                0xE134_0004,
                0x2000,
                // MOVE SCRATCHA0 + 0x10 TO SFBR.
                0x7634_1000,
                0,
                // JUMP 0x1100 IF SFBR == 0x21 (else INT 1).
                0x800C_0021,
                0x1100,
                0x9808_0000,
                1,
            ],
        );
        put(
            &mut ram,
            0x1100,
            &[
                // MOVE SFBR | 0x80 TO SCRATCHB0 (0x68: from SFBR).
                0x6A5C_8000,
                0,
                // STORE SCRATCHB, 1, TO 0x2200.
                0xE05C_0001,
                0x2200,
                // MOVE MEMORY 4, 0x2000, 0x2300.
                0xC000_0004,
                0x2000,
                0x2300,
                // CALL 0x1200, RETURN lands on the INTFLY, then INT 2.
                0x8808_0000,
                0x1200,
                0x9818_0000,
                0,
                0x9808_0000,
                2,
            ],
        );
        put(&mut ram, 0x1200, &[0x9008_0000, 0]);
        start(&mut c, SCRIPT, &mut ram);
        assert_eq!(c.read(1, reg::DSPS as u32), 2, "the jump was taken");
        assert_eq!(c.read(1, reg::SCRATCHA as u32), 0x4433_2211);
        assert_eq!(ram[0x2200], 0xA1);
        assert_eq!(&ram[0x2300..0x2304], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::INTF, istat::INTF);
        set8(&mut c, reg::ISTAT, istat::INTF, &mut ram);
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::INTF, 0);
        // A table-indirect MOVE (message out from DSA + 8).
        c.write(1, reg::DSA as u32, 0x2100, !0, &mut ram);
        put(
            &mut ram,
            SCRIPT,
            &[0x4100_0000, 0, 0x1E00_0000, 8, 0x9808_0000, 3],
        );
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(c.read(1, reg::DSPS as u32), 3);
        assert_eq!(
            c.bus_phase(),
            Some(phase::COMMAND),
            "four message bytes taken"
        );
        assert_eq!(word(&ram, 0x2108), 4);
    }

    #[test]
    fn scripts_run_from_the_scripts_ram_through_the_slot() {
        use crate::pci::{Card, PciSlots, SlotInfo};
        let mut slots = PciSlots::new();
        let slot = SlotInfo {
            name: "2",
            dev: 0x12,
            irq: 0x34,
        };
        slots.insert(slot, Card::by_name("scsi-53c875").unwrap());
        let mut ram = vec![0u8; 0x10000];
        {
            let f = slots.function(0x12).unwrap();
            assert_eq!(f.read(0), 0x000F_1000);
            assert_eq!(f.read(8) >> 8, 0x01_0000);
            f.write(0x14, 0x8100_0000);
            f.write(0x18, 0x8100_1000);
        }
        // INT 0x55 in the SCRIPTS RAM, written through its window
        // (big-endian stores, as a PowerPC driver would byte-swap them).
        assert!(slots.write(0x8100_1000, 0x0000_0898, 4, &mut ram));
        assert!(slots.write(0x8100_1004, 0x5500_0000, 4, &mut ram));
        // DSP <- the SCRIPTS RAM's address (byte-reversed store).
        assert!(slots.write(0x8100_002C, 0x0010_0081, 4, &mut ram));
        assert_eq!(slots.read(0x8100_0030, 4), Some(0x5500_0000), "DSPS");
        assert_eq!(slots.read(0x8100_000C, 1), Some(0x84), "DSTAT");
    }

    /// The power-on values ATTO's driver compares after a software reset
    /// before it sets the bus up (its self-test: a register table, the
    /// chip type, the scratch registers, the DMA FIFO).
    #[test]
    fn a_reset_chip_reads_as_the_drivers_table_expects() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        set8(&mut c, reg::SCID, 7, &mut ram);
        set8(&mut c, reg::ISTAT, istat::SRST, &mut ram);
        set8(&mut c, reg::ISTAT, 0, &mut ram);
        // (expected, mask, register) entries from the ROM's driver.
        for (want, mask, r) in [
            (0xC0, 0xFB, reg::SCNTL0),
            (0x00, 0x6F, reg::SCID),
            (0x80, 0xFD, reg::DSTAT),
            (0x02, 0xF2, reg::SSTAT2),
            (0x0F, 0xDF, reg::GPCNTL),
            (0xF0, 0xFF, reg::CTEST1),
            (0x01, 0xCF, reg::CTEST2),
            (0x00, 0x0F, reg::CTEST3),
            (0x00, 0x7F, reg::DFIFO),
            (0x00, 0x0F, reg::MACNTL),
        ] {
            assert_eq!(reg8(&mut c, r) & mask, want, "register {r:02x}");
        }
        // The chip type stays 0111 whatever is written.
        set8(&mut c, reg::MACNTL, 0x05, &mut ram);
        assert_eq!(reg8(&mut c, reg::MACNTL), MACNTL_TYPE | 0x05);
        set8(&mut c, reg::MACNTL, 0, &mut ram);
        assert_eq!(reg8(&mut c, reg::MACNTL) & 0xF0, 0x70);
    }

    /// CTEST6 fills and empties the DMA FIFO lane CTEST4 selects, first in
    /// first out; CTEST1, DFIFO and DSTAT's DFE follow it and CTEST3's CLF
    /// empties it.
    #[test]
    fn the_dma_fifo_lanes_fill_and_empty_through_ctest6() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        let pattern = [[0x01, 0x10, 0xA5], [0x02, 0x20, 0x5A], [0x04, 0x40, 0x11]];
        for round in 0..3 {
            for (lane, bytes) in pattern.iter().enumerate() {
                set8(&mut c, reg::CTEST4, 0x04 | lane as u8, &mut ram);
                set8(&mut c, reg::CTEST6, bytes[round], &mut ram);
            }
        }
        assert_eq!(reg8(&mut c, reg::DFIFO), 9);
        assert_eq!(reg8(&mut c, reg::CTEST1), 0x80, "only lane 3 empty");
        assert_eq!(reg8(&mut c, reg::DSTAT) & dstat::DFE, 0);
        for (lane, bytes) in pattern.iter().enumerate() {
            set8(&mut c, reg::CTEST4, 0x04 | lane as u8, &mut ram);
            for &b in bytes {
                assert_eq!(reg8(&mut c, reg::CTEST6), b, "lane {lane}");
            }
        }
        assert_eq!(reg8(&mut c, reg::DSTAT) & dstat::DFE, dstat::DFE);
        set8(&mut c, reg::CTEST4, 0x04, &mut ram);
        set8(&mut c, reg::CTEST6, 0x99, &mut ram);
        set8(&mut c, reg::CTEST3, 0x04, &mut ram);
        assert_eq!(reg8(&mut c, reg::DFIFO), 0, "CLF emptied it");
        assert_eq!(reg8(&mut c, reg::CTEST3) & 0x04, 0);
    }

    /// A byte load through the slot reads that register alone: reading
    /// CTEST4 leaves the FIFO byte in CTEST6, reading SSTAT0 leaves DSTAT.
    #[test]
    fn a_byte_load_has_only_its_own_registers_side_effects() {
        use crate::pci::{Card, PciSlots, SlotInfo};
        let mut slots = PciSlots::new();
        let slot = SlotInfo {
            name: "2",
            dev: 0x12,
            irq: 0x34,
        };
        slots.insert(slot, Card::by_name("scsi-53c875").unwrap());
        let mut ram = vec![0u8; 0x10000];
        slots.function(0x12).unwrap().write(0x14, 0x8100_0000);
        assert!(slots.write(0x8100_0021, 0x04, 1, &mut ram), "CTEST4");
        assert!(slots.write(0x8100_0023, 0x5A, 1, &mut ram), "CTEST6");
        assert_eq!(slots.read(0x8100_0021, 1), Some(0x04));
        assert_eq!(slots.read(0x8100_0023, 1), Some(0x5A), "still in the FIFO");
        // An INT in the SCRIPTS RAM leaves SIR in DSTAT until DSTAT itself
        // is read.
        slots.function(0x12).unwrap().write(0x18, 0x8100_1000);
        assert!(slots.write(0x8100_1000, 0x0000_0898, 4, &mut ram));
        assert!(slots.write(0x8100_1004, 0x0900_0000, 4, &mut ram));
        assert!(slots.write(0x8100_002C, 0x0010_0081, 4, &mut ram));
        assert_eq!(slots.read(0x8100_000D, 1), Some(0), "SSTAT0");
        assert_eq!(slots.read(0x8100_000C, 1), Some(0x84), "DSTAT kept SIR");
        assert_eq!(
            slots.read(0x8100_000C, 1),
            Some(0x80),
            "and gave it up once"
        );
    }

    /// SCRIPTS read registers as the host does: MOVE SSTAT1 TO SFBR gives
    /// the bus phase and MOVE CTEST2 TO SFBR clears SIGP.
    #[test]
    fn scripts_see_the_phase_and_clear_sigp_through_register_moves() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        ram[0x2000] = 0x80;
        put(
            &mut ram,
            SCRIPT,
            &[
                // SELECT ATN 0, MOVE 1 MSG OUT (IDENTIFY): COMMAND phase.
                0x4100_0000,
                0,
                0x0E00_0001,
                0x2000,
                // MOVE SSTAT1 TO SFBR, STORE SCRATCHA... via SFBR to 0x2100.
                0x720E_0000,
                0,
                0x6A34_0000,
                0,
                0xE034_0001,
                0x2100,
                // MOVE CTEST2 TO SFBR, INT 1.
                0x721A_0000,
                0,
                0x9808_0000,
                1,
            ],
        );
        set8(&mut c, reg::ISTAT, istat::SIGP, &mut ram);
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(c.read(1, reg::DSPS as u32), 1);
        assert_eq!(ram[0x2100], phase::COMMAND, "SSTAT1's phase bits");
        assert_eq!(reg8(&mut c, reg::SFBR), 0x41, "DACK and the SIGP copy");
        assert_eq!(reg8(&mut c, reg::ISTAT) & istat::SIGP, 0, "cleared");
    }

    /// The target rejects a synchronous transfer request; the initiator
    /// raises ATN and lets ACK go, and the target takes another message
    /// before going on to COMMAND.
    #[test]
    fn atn_raised_before_ack_is_let_go_brings_message_out() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        // IDENTIFY and SDTR.
        ram[0x2000..0x2006].copy_from_slice(&[0x80, 0x01, 0x03, 0x01, 0x19, 0x08]);
        ram[0x2010] = 0x08; // NO OPERATION
        put(
            &mut ram,
            SCRIPT,
            &[
                0x4100_0000,
                0,
                0x0E00_0006,
                0x2000,
                // MOVE 1 MSG IN (the reject), SET ATN, CLEAR ACK.
                0x0F00_0001,
                0x2020,
                0x5800_0008,
                0,
                0x6000_0040,
                0,
                // MOVE 1 MSG OUT (the NOP), INT 2.
                0x0E00_0001,
                0x2010,
                0x9808_0000,
                2,
            ],
        );
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(c.read(1, reg::DSPS as u32), 2, "no phase mismatch");
        assert_eq!(ram[0x2020], 0x07, "MESSAGE REJECT");
        assert_eq!(c.bus_phase(), Some(phase::COMMAND));
    }

    #[test]
    fn its_disks_answer_as_a_drive_drive_setup_supports() {
        let mut c = card();
        let mut ram = vec![0u8; 0x10000];
        command_script(&mut ram, &[0x12, 0, 0, 0, 36, 0], 36);
        start(&mut c, SCRIPT, &mut ram);
        finish(&mut c, &mut ram);
        assert_eq!(&ram[0x3008..0x3010], b"QUANTUM ");
        assert_eq!(&ram[0x3010..0x3018], b"FIREBALL");
    }
}
