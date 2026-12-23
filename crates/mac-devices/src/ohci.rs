//! An OHCI 1.0a USB host controller with its root hub and the transfer
//! engine: KeyLargo's two on the G4 (PCI `106B:0019` at devices
//! `0x18`/`0x19`) and the PCI USB card ([`crate::usb_card`]).
//!
//! Registers are little-endian words (offsets from the BAR): `0x00`
//! revision (`0x10`), `0x04` HcControl (CBSR 1-0, PLE 2, IE 3, CLE 4, BLE
//! 5, HCFS 7-6: 0 reset, 1 resume, 2 operational, 3 suspend), `0x08`
//! HcCommandStatus (HCR 0 resets the controller and clears itself, CLF 1,
//! BLF 2), `0x0C` HcInterruptStatus (a one written clears), `0x10`/`0x14`
//! HcInterruptEnable/Disable (bit 31 MIE), `0x18` HcHCCA, `0x1C`
//! HcPeriodCurrentED, `0x20`/`0x24` HcControlHeadED/CurrentED, `0x28`/`0x2C`
//! HcBulkHeadED/CurrentED, `0x30` HcDoneHead, `0x34` HcFmInterval, `0x38`
//! HcFmRemaining, `0x3C` HcFmNumber, `0x40` HcPeriodicStart, `0x44`
//! HcLSThreshold, `0x48`/`0x4C` HcRhDescriptorA/B, `0x50` HcRhStatus,
//! `0x54` + 4n HcRhPortStatus[n].
//!
//! Each 1 ms frame while operational: the frame number goes to the HCCA
//! (`+0x80`) with the start-of-frame interrupt; the interrupt list of the
//! frame (HCCA entry `frame % 32`) gets one TD per endpoint, then the
//! control and bulk lists (when enabled and filled) every TD the device
//! takes. Endpoint and transfer descriptors are the OHCI ones,
//! little-endian in memory: ED `FA/EN/D/S/K/F/MPS`, `TailP`, `HeadP` (H
//! halted, C toggle carry), `NextED`; general TD `R/DP/DI/T/EC/CC`, `CBP`,
//! `NextTD`, `BE`, with the buffer crossing at most one 4 KB page. A TD is
//! done when its buffer is used up, after a short IN packet (completion
//! code 0 with buffer rounding, 9 DataUnderrun without; the ED halts), on
//! a STALL (4) or with no device at the address (5, DeviceNotResponding);
//! a NAK leaves it for the next frame. Done TDs are linked onto the done
//! queue (their `NextTD`) and written to `HccaDoneHead` with the WDH
//! interrupt when the smallest delay-interrupt count runs out.
//! Isochronous endpoints are skipped.
//!
//! Root hub: port power follows HcRhDescriptorA: with NPS set (the reset
//! value) the ports are always powered; otherwise PSM 0 switches all
//! ports together with SetGlobalPower/ClearGlobalPower (HcRhStatus LPSC/
//! LPS) and PSM 1 each port with SetPortPower/ClearPortPower. USBRESET
//! (HcControl HCFS 0) resets the root hub, which removes switched power.
//! A device on a port that gets power, or that is attached
//! ([`Ohci::attach`]), shows as CCS (and LSDA) with CSC and the RHSC
//! interrupt: the Mac OS's root-hub driver resets the bus, powers the
//! ports and enumerates only what reports a connect-status change.
//! SetPortReset holds PRS for 10 ms, resets the device and then sets PES
//! and PRSC.

use crate::hid::{Handshake, HidDevice};

/// Interrupt status bits.
pub mod int {
    pub const SO: u32 = 1 << 0;
    pub const WDH: u32 = 1 << 1;
    pub const SF: u32 = 1 << 2;
    pub const RD: u32 = 1 << 3;
    pub const UE: u32 = 1 << 4;
    pub const FNO: u32 = 1 << 5;
    pub const RHSC: u32 = 1 << 6;
    pub const OC: u32 = 1 << 30;
    pub const MIE: u32 = 1 << 31;
}

/// Root-hub port status bits.
pub mod port {
    pub const CCS: u32 = 1 << 0;
    pub const PES: u32 = 1 << 1;
    pub const PSS: u32 = 1 << 2;
    pub const PRS: u32 = 1 << 4;
    pub const PPS: u32 = 1 << 8;
    pub const LSDA: u32 = 1 << 9;
    pub const CSC: u32 = 1 << 16;
    pub const PESC: u32 = 1 << 17;
    pub const PSSC: u32 = 1 << 18;
    pub const PRSC: u32 = 1 << 20;
}

/// Completion codes.
pub mod cc {
    pub const NO_ERROR: u32 = 0;
    pub const STALL: u32 = 4;
    pub const NOT_RESPONDING: u32 = 5;
    pub const DATA_UNDERRUN: u32 = 9;
}

/// Root-hub ports per controller.
pub const PORTS: usize = 2;

/// Device cycles (7.8336 MHz) per USB frame (1 ms).
pub const FRAME_CYCLES: u32 = 7_834;
/// How long a port reset lasts, in frames (ms).
const RESET_FRAMES: u32 = 10;

const HCFS: u32 = 3 << 6;
const HCFS_RESET: u32 = 0;
const HCFS_OPERATIONAL: u32 = 2 << 6;
const PLE: u32 = 1 << 2;
const CLE: u32 = 1 << 4;
const BLE: u32 = 1 << 5;
const CLF: u32 = 1 << 1;
const BLF: u32 = 1 << 2;

/// Indexes into `ptrs` (registers `0x1C`-`0x30`).
const PERIOD_CUR: usize = 0;
const CONTROL_HEAD: usize = 1;
const CONTROL_CUR: usize = 2;
const BULK_HEAD: usize = 3;
const BULK_CUR: usize = 4;
const DONE_HEAD: usize = 5;

/// One transfer the engine carried out (for diagnostics and tests).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Transfer {
    pub frame: u32,
    pub address: u8,
    pub endpoint: u8,
    /// 0 SETUP, 1 OUT, 2 IN.
    pub pid: u8,
    /// Bytes moved.
    pub bytes: usize,
    pub cc: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ohci {
    control: u32,
    status: u32,
    int_status: u32,
    int_enable: u32,
    hcca: u32,
    ptrs: [u32; 6],
    fm_interval: u32,
    fm_number: u32,
    periodic_start: u32,
    ls_threshold: u32,
    rh_a: u32,
    rh_b: u32,
    rh_status: u32,
    ports: [u32; PORTS],
    /// Frames left in a port's reset.
    reset_left: [u32; PORTS],
    /// Whether each port has power.
    powered: [bool; PORTS],
    /// The devices plugged into the root-hub ports.
    pub devices: [Option<HidDevice>; PORTS],
    /// Guest RAM the controller wrote (HCCA, TDs, EDs, transfer data) since
    /// the machine last took the list: for the processor's instruction
    /// cache, like a DBDMA channel's.
    #[serde(skip)]
    pub wrote: Vec<(u32, u32)>,
    frame_accum: u32,
    /// The done queue's delay-interrupt counter (7 = no interrupt asked).
    done_delay: u32,
    /// Frames counted while operational.
    pub frames: u64,
    /// The last transfers (at most 256 kept).
    pub log: Vec<Transfer>,
    /// TDs retired.
    pub completed: u64,
}

impl Ohci {
    pub fn new() -> Ohci {
        let mut o = Ohci {
            control: 0,
            status: 0,
            int_status: 0,
            int_enable: 0,
            hcca: 0,
            ptrs: [0; 6],
            fm_interval: 0,
            fm_number: 0,
            periodic_start: 0,
            ls_threshold: 0,
            rh_a: 0,
            rh_b: 0,
            rh_status: 0,
            ports: [0; PORTS],
            reset_left: [0; PORTS],
            powered: [false; PORTS],
            devices: [None, None],
            wrote: Vec::new(),
            frame_accum: 0,
            done_delay: 7,
            frames: 0,
            log: Vec::new(),
            completed: 0,
        };
        o.reset();
        o
    }

    /// The software reset (HCR) and the power-on state: USBRESET, the
    /// default frame interval. The root hub keeps its devices; each shows
    /// as newly connected and disabled.
    fn reset(&mut self) {
        self.control = 0;
        self.status = 0;
        self.int_status = 0;
        self.int_enable = 0;
        self.hcca = 0;
        self.ptrs = [0; 6];
        self.fm_interval = 0x2EDF;
        self.fm_number = 0;
        self.periodic_start = 0;
        self.ls_threshold = 0x628;
        // NDP ports, no power switching (all ports powered), no
        // over-current protection; POTPGT 1 (2 ms).
        self.rh_a = 0x0100_1200 | PORTS as u32;
        self.rh_b = 0;
        self.rh_status = 0;
        self.done_delay = 7;
        self.reset_left = [0; PORTS];
        for n in 0..PORTS {
            self.powered[n] = false;
            self.ports[n] = 0;
            self.set_power(n, true);
        }
    }

    /// No power switching: the ports are always powered.
    fn no_power_switching(&self) -> bool {
        self.rh_a & (1 << 9) != 0
    }

    /// Each port switched on its own (PSM), rather than all together.
    fn per_port_power(&self) -> bool {
        self.rh_a & (1 << 8) != 0
    }

    /// Switch port `n`'s power. A device on a port that gets power is seen
    /// as connected (CCS, CSC, RHSC); a port that loses power reads PPS,
    /// CCS and PES clear and its device starts over.
    fn set_power(&mut self, n: usize, on: bool) {
        let on = on || self.no_power_switching();
        if on == self.powered[n] {
            return;
        }
        self.powered[n] = on;
        self.reset_left[n] = 0;
        if on {
            self.ports[n] = port::PPS;
            if let Some(d) = self.devices[n].as_mut() {
                d.reset();
                self.ports[n] |= port::CCS | port::CSC;
                if d.low_speed() {
                    self.ports[n] |= port::LSDA;
                }
                self.int_status |= int::RHSC;
            }
        } else {
            let was = self.ports[n];
            self.ports[n] = was & 0x001F_0000;
            if was & port::CCS != 0 {
                self.ports[n] |= port::CSC;
                self.int_status |= int::RHSC;
            }
            if let Some(d) = self.devices[n].as_mut() {
                d.reset();
            }
        }
    }

    /// Plug a device into root-hub port `n` (0-based): connect status, the
    /// change bit and the root-hub status-change interrupt.
    pub fn attach(&mut self, n: usize, device: HidDevice) {
        let low = device.low_speed();
        self.devices[n] = Some(device);
        if !self.powered[n] {
            return;
        }
        self.ports[n] = port::PPS | port::CCS | port::CSC | if low { port::LSDA } else { 0 };
        self.int_status |= int::RHSC;
    }

    /// Unplug the device on port `n`.
    pub fn detach(&mut self, n: usize) -> Option<HidDevice> {
        let d = self.devices[n].take();
        if d.is_some() {
            self.ports[n] = port::PPS | port::CSC | (self.ports[n] & port::PES).wrapping_shl(16);
            self.int_status |= int::RHSC;
        }
        d
    }

    /// The interrupt line to the interrupt controller.
    pub fn irq(&self) -> bool {
        self.int_enable & int::MIE != 0 && self.int_status & self.int_enable & !int::MIE != 0
    }

    pub fn read(&self, off: u32) -> u32 {
        match off & !3 {
            0x00 => 0x10,
            0x04 => self.control,
            0x08 => self.status,
            0x0C => self.int_status,
            0x10 | 0x14 => self.int_enable,
            0x18 => self.hcca,
            o @ 0x1C..=0x30 => self.ptrs[((o - 0x1C) / 4) as usize],
            0x34 => self.fm_interval,
            0x38 => {
                // Frame remaining: what is left of the current frame (the
                // toggle bit from the interval).
                let fi = self.fm_interval & 0x3FFF;
                let left = fi.saturating_sub(self.frame_accum * fi / FRAME_CYCLES);
                (self.fm_interval & 0x8000_0000) | left
            }
            0x3C => self.fm_number,
            0x40 => self.periodic_start,
            0x44 => self.ls_threshold,
            0x48 => self.rh_a,
            0x4C => self.rh_b,
            0x50 => self.rh_status,
            o @ 0x54.. => {
                let n = ((o - 0x54) / 4) as usize;
                self.ports.get(n).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// A store of the bytes `mask` selects into the little-endian register
    /// at `off` (a narrower store than a word). The write-one-to-clear and
    /// write-one-to-set registers see only the bytes written; the others
    /// keep their other bytes.
    pub fn write_masked(&mut self, off: u32, le: u32, mask: u32) {
        let off = off & !3;
        let merged = if matches!(off, 0x08 | 0x0C | 0x10 | 0x14 | 0x50 | 0x54..) {
            le & mask
        } else {
            (self.read(off) & !mask) | (le & mask)
        };
        self.write(off, merged);
    }

    /// Reset to the power-on state, keeping the devices plugged in (each
    /// reset, with the input it still has waiting).
    pub fn power_on(&mut self) {
        let devices = std::mem::take(&mut self.devices);
        *self = Ohci::new();
        for (n, d) in devices.into_iter().enumerate() {
            if let Some(mut d) = d {
                d.reset();
                self.attach(n, d);
            }
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        match off & !3 {
            0x04 => {
                let old = self.control & HCFS;
                self.control = v & 0x7FF;
                let new = self.control & HCFS;
                if old != HCFS_OPERATIONAL && new == HCFS_OPERATIONAL {
                    self.frame_accum = 0;
                }
                if new == HCFS_RESET && old != HCFS_RESET {
                    // USBRESET resets the root hub: switched power goes
                    // off, every port is disabled and its device starts
                    // over.
                    for n in 0..PORTS {
                        self.set_power(n, false);
                        self.ports[n] &= !(port::PES | port::PSS);
                        if let Some(d) = self.devices[n].as_mut() {
                            d.reset();
                        }
                    }
                }
            }
            0x08 => {
                if v & 1 != 0 {
                    self.reset();
                    return;
                }
                // CLF, BLF, OCR are set by writing ones.
                self.status |= v & 0xE;
            }
            0x0C => self.int_status &= !v,
            0x10 => self.int_enable |= v,
            0x14 => self.int_enable &= !v,
            0x18 => self.hcca = v & !0xFF,
            o @ 0x20..=0x2C => self.ptrs[((o - 0x1C) / 4) as usize] = v & !0xF,
            0x34 => self.fm_interval = v,
            0x40 => self.periodic_start = v & 0x3FFF,
            0x44 => self.ls_threshold = v & 0xFFF,
            0x48 => {
                // NDP is read-only; the rest is writable.
                self.rh_a = (v & !0xFF) | PORTS as u32;
                if self.no_power_switching() {
                    for n in 0..PORTS {
                        self.set_power(n, true);
                    }
                }
            }
            0x4C => self.rh_b = v,
            0x50 => {
                // CCIC (bit 17) clears when written with a one; the ports
                // are always powered, so LPSC/LPS change nothing. DRWE (15)
                // is set by SetRemoteWakeupEnable, cleared by CRWE (31).
                if v & (1 << 17) != 0 {
                    self.rh_status &= !(1 << 17);
                }
                if v & (1 << 15) != 0 {
                    self.rh_status |= 1 << 15;
                }
                if v & (1 << 31) != 0 {
                    self.rh_status &= !(1 << 15);
                }
                // LPS (0) ClearGlobalPower, LPSC (16) SetGlobalPower: all
                // ports when switched together.
                if !self.per_port_power() {
                    for n in 0..PORTS {
                        if v & 1 != 0 {
                            self.set_power(n, false);
                        }
                        if v & (1 << 16) != 0 {
                            self.set_power(n, true);
                        }
                    }
                }
            }
            o @ 0x54.. => {
                let n = ((o - 0x54) / 4) as usize;
                if n < PORTS {
                    self.port_write(n, v);
                }
            }
            _ => {}
        }
    }

    /// A write to HcRhPortStatus[n]: each one bit is a command.
    fn port_write(&mut self, n: usize, v: u32) {
        if self.powered[n] {
            self.port_command(n, v);
        } else {
            // Without power the port only takes power.
            self.ports[n] &= !(v & 0x001F_0000);
        }
        // Bits 8/9: SetPortPower/ClearPortPower, when ports are switched
        // one by one.
        if self.per_port_power() {
            if v & (1 << 9) != 0 {
                self.set_power(n, false);
            }
            if v & (1 << 8) != 0 {
                self.set_power(n, true);
            }
        }
    }

    /// The enable/suspend/reset commands of a port-status write, and the
    /// change bits it clears.
    fn port_command(&mut self, n: usize, v: u32) {
        let p = &mut self.ports[n];
        // The change bits (16-20) clear when written with ones.
        *p &= !(v & 0x001F_0000);
        let connected = *p & port::CCS != 0;
        // Bit 0: ClearPortEnable.
        if v & 1 != 0 {
            *p &= !port::PES;
        }
        // Bit 1: SetPortEnable (with no device: a connect status change).
        if v & 2 != 0 {
            if connected {
                *p |= port::PES;
            } else {
                *p |= port::CSC;
            }
        }
        // Bit 2: SetPortSuspend.
        if v & 4 != 0 && connected {
            *p |= port::PSS;
        }
        // Bit 3: ClearSuspendStatus (resume).
        if v & 8 != 0 && *p & port::PSS != 0 {
            *p &= !port::PSS;
            *p |= port::PSSC;
            self.int_status |= int::RHSC;
        }
        // Bit 4: SetPortReset.
        if v & 0x10 != 0 {
            if connected {
                *p |= port::PRS;
                self.reset_left[n] = RESET_FRAMES;
            } else {
                *p |= port::CSC;
            }
        }
    }

    /// Advance by `cycles` device cycles; `ram` is where the HCCA and the
    /// descriptors live.
    /// A little-endian word written into guest memory, noted in `wrote`.
    fn put(&mut self, ram: &mut [u8], a: u32, v: u32) {
        put32(ram, a, v);
        note(&mut self.wrote, a, a.wrapping_add(4));
    }

    pub fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        self.frame_accum += cycles;
        while self.frame_accum >= FRAME_CYCLES {
            self.frame_accum -= FRAME_CYCLES;
            self.root_hub_frame();
            if self.control & HCFS == HCFS_OPERATIONAL {
                self.frame(ram);
            }
        }
        if self.control & HCFS != HCFS_OPERATIONAL {
            self.frame_accum = self.frame_accum.min(FRAME_CYCLES - 1);
        }
    }

    /// Port resets run on their own clock.
    fn root_hub_frame(&mut self) {
        for n in 0..PORTS {
            if self.reset_left[n] == 0 {
                continue;
            }
            self.reset_left[n] -= 1;
            if self.reset_left[n] == 0 {
                self.ports[n] &= !port::PRS;
                if let Some(d) = self.devices[n].as_mut() {
                    d.reset();
                    self.ports[n] |= port::PES | port::PRSC;
                } else {
                    self.ports[n] |= port::PRSC;
                }
                self.int_status |= int::RHSC;
            }
        }
    }

    /// One operational frame.
    fn frame(&mut self, ram: &mut [u8]) {
        self.frames += 1;
        let old = self.fm_number;
        self.fm_number = (self.fm_number + 1) & 0xFFFF;
        if (old ^ self.fm_number) & 0x8000 != 0 {
            self.int_status |= int::FNO;
        }
        // HccaFrameNumber (and the pad word) at HCCA + 0x80.
        self.put(ram, self.hcca + 0x80, self.fm_number);
        self.int_status |= int::SF;

        // The interrupt list of this frame.
        if self.control & PLE != 0 {
            let mut ed = get32(ram, self.hcca + 4 * (self.fm_number & 31)) & !0xF;
            let mut guard = 0;
            while ed != 0 && guard < 64 {
                self.ptrs[PERIOD_CUR] = ed;
                self.service_ed(ram, ed, 1);
                ed = get32(ram, ed + 12) & !0xF;
                guard += 1;
            }
            self.ptrs[PERIOD_CUR] = 0;
        }
        // The control list, then the bulk list.
        for (enable, filled, head, cur) in [
            (CLE, CLF, CONTROL_HEAD, CONTROL_CUR),
            (BLE, BLF, BULK_HEAD, BULK_CUR),
        ] {
            if self.control & enable == 0 || self.status & filled == 0 {
                continue;
            }
            self.status &= !filled;
            let mut ed = self.ptrs[head];
            let mut guard = 0;
            let mut found = false;
            while ed != 0 && guard < 64 {
                self.ptrs[cur] = ed;
                found |= self.service_ed(ram, ed, 32) > 0;
                ed = get32(ram, ed + 12) & !0xF;
                guard += 1;
            }
            self.ptrs[cur] = 0;
            if found {
                self.status |= filled;
            }
        }

        // The done queue.
        if self.ptrs[DONE_HEAD] != 0 && self.int_status & int::WDH == 0 {
            if self.done_delay == 0 {
                let mut head = self.ptrs[DONE_HEAD];
                if self.int_status & self.int_enable & !int::WDH & !int::MIE != 0 {
                    head |= 1;
                }
                self.put(ram, self.hcca + 0x84, head);
                self.ptrs[DONE_HEAD] = 0;
                self.done_delay = 7;
                self.int_status |= int::WDH;
            } else if self.done_delay != 7 {
                self.done_delay -= 1;
            }
        }
    }

    /// Work on one endpoint: up to `limit` TDs; returns the TDs that were
    /// there to look at (0 when the ED is skipped, halted or empty).
    fn service_ed(&mut self, ram: &mut [u8], ed: u32, limit: u32) -> u32 {
        let mut seen = 0;
        while seen < limit {
            let flags = get32(ram, ed);
            let tail = get32(ram, ed + 4) & !0xF;
            let head = get32(ram, ed + 8);
            // Skip, isochronous, halted, or no TD queued.
            if flags & (1 << 14) != 0 || flags & (1 << 15) != 0 || head & 1 != 0 {
                return seen;
            }
            let td = head & !0xF;
            if td == tail || td == 0 {
                return seen;
            }
            seen += 1;
            if !self.run_td(ram, ed, td) {
                // NAK: try again next time.
                return seen;
            }
        }
        seen
    }

    /// Carry out one general TD. False when the device NAKed and the TD
    /// stays queued.
    fn run_td(&mut self, ram: &mut [u8], ed: u32, td: u32) -> bool {
        let flags = get32(ram, ed);
        let fa = (flags & 0x7F) as u8;
        let en = ((flags >> 7) & 0xF) as u8;
        let mps = (((flags >> 16) & 0x7FF) as usize).max(1);
        let tdf = get32(ram, td);
        let mut cbp = get32(ram, td + 4);
        let next = get32(ram, td + 8) & !0xF;
        let be = get32(ram, td + 12);
        // Direction: from the ED unless it says "from the TD".
        let pid = match (flags >> 11) & 3 {
            1 => 1,
            2 => 2,
            _ => ((tdf >> 19) & 3) as u8,
        };
        let head = get32(ram, ed + 8);
        let mut toggle = if tdf & (1 << 25) != 0 {
            (tdf >> 24) & 1
        } else {
            (head >> 1) & 1
        };
        let rounding = tdf & (1 << 18) != 0;
        let mut left = if cbp == 0 { 0 } else { buffer_len(cbp, be) };

        // The device at the address, on an enabled port.
        let dev_port = (0..PORTS).find(|&n| {
            self.ports[n] & port::PES != 0
                && self.devices[n].as_ref().is_some_and(|d| d.address == fa)
        });
        let mut moved = 0usize;
        let mut code = cc::NO_ERROR;
        let mut done = false;
        let mut nak = false;
        match dev_port {
            None => {
                code = cc::NOT_RESPONDING;
                done = true;
            }
            Some(n) => {
                let dev = self.devices[n].as_mut().expect("found");
                loop {
                    let chunk = left.min(mps);
                    let hs = match pid {
                        0 => {
                            let data = read_buffer(ram, cbp, be, 0, chunk);
                            dev.setup(&data)
                        }
                        1 => {
                            let data = read_buffer(ram, cbp, be, 0, chunk);
                            dev.data_out(en, &data)
                        }
                        _ => dev.data_in(en, chunk),
                    };
                    match hs {
                        Handshake::Nak => {
                            nak = true;
                            break;
                        }
                        Handshake::Stall => {
                            code = cc::STALL;
                            done = true;
                            break;
                        }
                        Handshake::Ack(data) => {
                            let n = if pid == 2 {
                                let n = data.len().min(chunk);
                                write_buffer(ram, cbp, be, &data[..n]);
                                note_buffer(&mut self.wrote, cbp, be, n);
                                n
                            } else {
                                chunk
                            };
                            moved += n;
                            left -= n;
                            if left > 0 {
                                cbp = advance_cbp(cbp, be, n);
                            }
                            toggle ^= 1;
                            if pid == 2 && n < chunk {
                                // A short packet.
                                if !rounding {
                                    code = cc::DATA_UNDERRUN;
                                }
                                done = true;
                                break;
                            }
                            if left == 0 {
                                done = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if self.log.len() >= 256 {
            self.log.remove(0);
        }
        if !nak || moved > 0 {
            self.log.push(Transfer {
                frame: self.fm_number,
                address: fa,
                endpoint: en,
                pid,
                bytes: moved,
                cc: code,
            });
        }
        if !done {
            // NAK (perhaps after some packets): keep the progress.
            if moved > 0 {
                self.put(ram, td + 4, cbp);
                let tdf = (tdf & !(3 << 24)) | 2 << 24 | toggle << 24;
                self.put(ram, td, tdf);
            }
            return false;
        }
        // Retire the TD: its CBP (0 when the buffer was used up), its
        // completion code and toggle, the ED's head moved on (halted on an
        // error), the TD onto the done queue.
        let cbp_out = if left == 0 || cbp == 0 {
            0
        } else {
            advance_cbp(cbp, be, 0)
        };
        self.put(ram, td + 4, cbp_out);
        let tdf =
            (tdf & !(0xF << 28) & !(3 << 26) & !(3 << 24)) | code << 28 | 2 << 24 | toggle << 24;
        self.put(ram, td, tdf);
        let halted = u32::from(code != cc::NO_ERROR);
        self.put(ram, ed + 8, next | toggle << 1 | halted);
        self.put(ram, td + 8, self.ptrs[DONE_HEAD]);
        self.ptrs[DONE_HEAD] = td;
        let di = (tdf >> 21) & 7;
        // An error completes at once.
        let di = if code != cc::NO_ERROR { 0 } else { di };
        if di != 7 {
            self.done_delay = self.done_delay.min(di);
        }
        self.completed += 1;
        true
    }
}

impl Default for Ohci {
    fn default() -> Self {
        Ohci::new()
    }
}

fn get32(ram: &[u8], a: u32) -> u32 {
    let a = a as usize;
    ram.get(a..a + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn put32(ram: &mut [u8], a: u32, v: u32) {
    let a = a as usize;
    if let Some(b) = ram.get_mut(a..a + 4) {
        b.copy_from_slice(&v.to_le_bytes());
    }
}

/// The length of a TD buffer from `cbp` to `be` (inclusive), which may
/// cross one page boundary.
fn buffer_len(cbp: u32, be: u32) -> usize {
    if cbp & !0xFFF == be & !0xFFF {
        (be.wrapping_sub(cbp) as usize & 0x1FFF) + 1
    } else {
        (0x1000 - (cbp & 0xFFF) as usize) + (be & 0xFFF) as usize + 1
    }
}

/// The physical address of byte `k` of the buffer.
fn buffer_addr(cbp: u32, be: u32, k: usize) -> u32 {
    let first = 0x1000 - (cbp & 0xFFF) as usize;
    if cbp & !0xFFF == be & !0xFFF || k < first {
        cbp + k as u32
    } else {
        (be & !0xFFF) + (k - first) as u32
    }
}

fn advance_cbp(cbp: u32, be: u32, n: usize) -> u32 {
    buffer_addr(cbp, be, n)
}

fn read_buffer(ram: &[u8], cbp: u32, be: u32, from: usize, n: usize) -> Vec<u8> {
    (from..from + n)
        .map(|k| {
            ram.get(buffer_addr(cbp, be, k) as usize)
                .copied()
                .unwrap_or(0)
        })
        .collect()
}

/// Note a write of guest memory `lo..hi` in a controller's list.
fn note(wrote: &mut Vec<(u32, u32)>, lo: u32, hi: u32) {
    match wrote.last_mut() {
        Some(last) if lo <= last.1 && hi >= last.0 => {
            *last = (last.0.min(lo), last.1.max(hi));
        }
        _ => wrote.push((lo, hi)),
    }
}

/// Note `len` bytes of transfer data written into a TD's buffer (which may
/// continue on a second page).
fn note_buffer(wrote: &mut Vec<(u32, u32)>, cbp: u32, be: u32, len: usize) {
    if len == 0 {
        return;
    }
    let first = buffer_addr(cbp, be, 0);
    let last = buffer_addr(cbp, be, len - 1);
    if first >> 12 == last >> 12 {
        note(wrote, first, last + 1);
    } else {
        note(wrote, first, (first | 0xFFF) + 1);
        note(wrote, last & !0xFFF, last + 1);
    }
}

fn write_buffer(ram: &mut [u8], cbp: u32, be: u32, data: &[u8]) {
    for (k, &b) in data.iter().enumerate() {
        if let Some(m) = ram.get_mut(buffer_addr(cbp, be, k) as usize) {
            *m = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_then_operational_counts_frames_into_the_hcca() {
        let mut o = Ohci::new();
        let mut ram = vec![0u8; 0x10000];
        assert_eq!(o.read(0x00), 0x10);
        o.write(0x08, 1);
        assert_eq!(o.read(0x08) & 1, 0, "HCR clears itself");
        assert_eq!(o.read(0x34), 0x2EDF);
        assert_eq!(o.read(0x48) & 0xFF, PORTS as u32);
        // No device on the ports.
        assert_eq!(o.read(0x54) & 1, 0);
        o.write(0x18, 0x8000);
        o.write(0x10, int::MIE | int::SF);
        o.write(0x04, 2 << 6);
        o.advance(FRAME_CYCLES * 3, &mut ram);
        assert_eq!(o.read(0x3C), 3);
        assert_eq!(u16::from_le_bytes([ram[0x8080], ram[0x8081]]), 3);
        assert!(o.irq());
        o.write(0x0C, int::SF);
        assert!(!o.irq());
        // Suspended: no frames.
        o.write(0x04, 3 << 6);
        o.advance(FRAME_CYCLES * 3, &mut ram);
        assert_eq!(o.read(0x3C), 3);
    }

    #[test]
    fn buffers_may_cross_one_page() {
        assert_eq!(buffer_len(0x1000, 0x1007), 8);
        assert_eq!(buffer_len(0x1FFC, 0x5003), 8);
        assert_eq!(buffer_addr(0x1FFC, 0x5003, 3), 0x1FFF);
        assert_eq!(buffer_addr(0x1FFC, 0x5003, 4), 0x5000);
    }

    /// A host-side rig: RAM with the HCCA at 0x1000, EDs from 0x2000, TDs
    /// from 0x3000, buffers from 0x4000, and a controller with a keyboard
    /// on port 1 and a mouse on port 2.
    struct Rig {
        o: Ohci,
        ram: Vec<u8>,
        next_td: u32,
        next_buf: u32,
    }

    const HCCA: u32 = 0x1000;
    const CONTROL_ED: u32 = 0x2000;
    const INTERRUPT_ED: u32 = 0x2040;

    impl Rig {
        fn new() -> Rig {
            let mut o = Ohci::new();
            o.attach(0, HidDevice::keyboard());
            o.attach(1, HidDevice::mouse());
            let mut r = Rig {
                o,
                ram: vec![0; 0x10000],
                next_td: 0x3000,
                next_buf: 0x4000,
            };
            r.o.write(0x18, HCCA);
            r.o.write(0x10, int::MIE | int::WDH | int::RHSC);
            r
        }

        fn frames(&mut self, n: u32) {
            self.o.advance(FRAME_CYCLES * n, &mut self.ram);
        }

        /// A fresh, empty TD (the tail of an ED's queue).
        fn blank_td(&mut self) -> u32 {
            let td = self.next_td;
            self.next_td += 16;
            for k in 0..4 {
                put32(&mut self.ram, td + 4 * k, 0);
            }
            td
        }

        /// Fill TD `td` (which becomes queued) and give it a new tail: (pid
        /// 0 SETUP, 1 OUT, 2 IN; data toggle from the TD when `toggle` is
        /// Some), `len` buffer bytes holding `data`. Returns the new tail.
        fn fill_td(
            &mut self,
            td: u32,
            pid: u32,
            toggle: Option<u32>,
            len: usize,
            data: &[u8],
            round: bool,
        ) -> u32 {
            let tail = self.blank_td();
            let t = toggle.map_or(0, |t| (2 | t) << 24);
            // Completion code "not accessed", DI 0.
            let flags = 0xF << 28 | t | pid << 19 | u32::from(round) << 18;
            let buf = if len == 0 { 0 } else { self.next_buf };
            if len > 0 {
                self.ram[buf as usize..buf as usize + data.len()].copy_from_slice(data);
                self.next_buf += (len as u32 + 15) & !15;
            }
            put32(&mut self.ram, td, flags);
            put32(&mut self.ram, td + 4, buf);
            put32(&mut self.ram, td + 8, tail);
            put32(
                &mut self.ram,
                td + 12,
                if len == 0 { 0 } else { buf + len as u32 - 1 },
            );
            tail
        }

        /// Write an ED: function address, endpoint, max packet, low speed,
        /// with an empty queue at `td`.
        fn ed(&mut self, ed: u32, fa: u32, en: u32, mps: u32, td: u32) {
            put32(&mut self.ram, ed, fa | en << 7 | 1 << 13 | mps << 16);
            put32(&mut self.ram, ed + 4, td);
            put32(&mut self.ram, ed + 8, td);
            put32(&mut self.ram, ed + 12, 0);
        }

        fn set_tail(&mut self, ed: u32, tail: u32) {
            put32(&mut self.ram, ed + 4, tail);
        }

        /// A control transfer to `fa` through the control list; returns
        /// the data read and every TD's completion code.
        fn control(&mut self, fa: u32, setup: [u8; 8], data_out: &[u8]) -> (Vec<u8>, Vec<u32>) {
            let first = self.blank_td();
            self.ed(CONTROL_ED, fa, 0, 8, first);
            let len = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
            let into = setup[0] & 0x80 != 0;
            let mut tds = vec![first];
            let mut tail = self.fill_td(first, 0, Some(0), 8, &setup, false);
            let data_td = tail;
            let mut data_buf = 0;
            if len > 0 {
                tds.push(tail);
                data_buf = self.next_buf;
                tail = self.fill_td(tail, if into { 2 } else { 1 }, Some(1), len, data_out, true);
            }
            tds.push(tail);
            tail = self.fill_td(tail, if into { 1 } else { 2 }, Some(1), 0, &[], false);
            self.set_tail(CONTROL_ED, tail);
            self.o.write(0x20, CONTROL_ED);
            self.o.write(0x04, HCFS_OPERATIONAL | CLE);
            self.o.write(0x08, CLF);
            self.frames(2);
            let codes = tds.iter().map(|&t| get32(&self.ram, t) >> 28).collect();
            let mut got = Vec::new();
            if into && len > 0 {
                // CBP is 0 when the whole buffer was used, else the next byte.
                let cbp = get32(&self.ram, data_td + 4);
                let n = if cbp == 0 {
                    len
                } else {
                    (cbp - data_buf) as usize
                };
                got = self.ram[data_buf as usize..data_buf as usize + n].to_vec();
            }
            (got, codes)
        }
    }

    #[test]
    fn a_device_reports_its_connection_and_a_port_reset_enables_it() {
        let mut r = Rig::new();
        // Low-speed devices on both ports, connect status changed.
        for p in [0x54, 0x58] {
            let s = r.o.read(p);
            assert_eq!(
                s & (port::CCS | port::LSDA | port::PPS | port::CSC),
                port::CCS | port::LSDA | port::PPS | port::CSC
            );
            assert_eq!(s & port::PES, 0);
        }
        assert!(r.o.irq(), "RHSC");
        r.o.write(0x54, port::CSC);
        r.o.write(0x0C, int::RHSC);
        // SetPortReset: PRS for 10 ms, then enabled with PRSC.
        r.o.write(0x54, 1 << 4);
        assert_ne!(r.o.read(0x54) & port::PRS, 0);
        r.frames(5);
        assert_ne!(r.o.read(0x54) & port::PRS, 0, "still resetting");
        r.frames(6);
        let s = r.o.read(0x54);
        assert_eq!(
            s & (port::PRS | port::PES | port::PRSC),
            port::PES | port::PRSC
        );
        assert!(r.o.irq());
        // ClearPortEnable.
        r.o.write(0x54, 1);
        assert_eq!(r.o.read(0x54) & port::PES, 0);
    }

    #[test]
    fn switched_port_power_reconnects_devices_after_a_bus_reset() {
        let mut r = Rig::new();
        r.o.write(0x54, port::CSC);
        r.o.write(0x58, port::CSC);
        // Ganged power switching (NPS and PSM clear), as the Mac OS sets it.
        r.o.write(0x48, 0x0A00_1002);
        r.o.write(0x04, HCFS_OPERATIONAL);
        // USBRESET removes switched power: nothing connected.
        r.o.write(0x04, HCFS_RESET);
        assert_eq!(r.o.read(0x54) & (port::PPS | port::CCS), 0);
        r.o.write(0x54, port::CSC);
        r.o.write(0x0C, int::RHSC);
        r.o.write(0x04, HCFS_OPERATIONAL);
        // SetGlobalPower: the keyboard is seen again, with a change.
        r.o.write(0x50, 1 << 16);
        let s = r.o.read(0x54);
        assert_eq!(
            s & (port::PPS | port::CCS | port::CSC),
            port::PPS | port::CCS | port::CSC
        );
        assert_ne!(r.o.read(0x0C) & int::RHSC, 0);
        // ClearGlobalPower.
        r.o.write(0x50, 1);
        assert_eq!(r.o.read(0x58) & port::CCS, 0);
    }

    /// Enumerate the keyboard at address 0 through SETUP/IN/OUT TDs.
    fn enumerate(r: &mut Rig) {
        r.o.write(0x54, 1 << 4);
        r.frames(11);
        // GET_DESCRIPTOR(device), 18 bytes in packets of 8.
        let (dev, codes) = r.control(0, [0x80, 6, 0, 1, 0, 0, 18, 0], &[]);
        assert_eq!(codes, vec![cc::NO_ERROR; 3]);
        assert_eq!(dev.len(), 18);
        assert_eq!(&dev[..2], &[18, 1]);
        // SET_ADDRESS 5: no data stage, an IN status stage.
        let (_, codes) = r.control(0, [0x00, 5, 5, 0, 0, 0, 0, 0], &[]);
        assert_eq!(codes, vec![cc::NO_ERROR; 2]);
        assert_eq!(r.o.devices[0].as_ref().unwrap().address, 5);
        // The configuration descriptor asked for in full (buffer rounding:
        // the device sends 34 of 255).
        let (cfg, codes) = r.control(5, [0x80, 6, 0, 2, 0, 0, 0xFF, 0], &[]);
        assert_eq!(codes, vec![cc::NO_ERROR; 3]);
        assert_eq!(cfg.len(), 34);
        assert_eq!(&cfg[9..18], &[9, 4, 0, 0, 1, 3, 1, 1, 0]);
        // SET_CONFIGURATION 1, SET_PROTOCOL boot, SET_IDLE 0.
        for setup in [
            [0x00, 9, 1, 0, 0, 0, 0, 0],
            [0x21, 11, 0, 0, 0, 0, 0, 0],
            [0x21, 10, 0, 0, 0, 0, 0, 0],
        ] {
            let (_, codes) = r.control(5, setup, &[]);
            assert_eq!(codes, vec![cc::NO_ERROR; 2]);
        }
        // SET_REPORT with one byte out: the LEDs.
        let (_, codes) = r.control(5, [0x21, 9, 0, 2, 0, 0, 1, 0], &[0x02]);
        assert_eq!(codes, vec![cc::NO_ERROR; 3]);
        let k = r.o.devices[0].as_ref().unwrap();
        assert_eq!((k.configuration, k.protocol, k.leds), (1, 0, 2));
    }

    #[test]
    fn setup_in_and_out_tds_enumerate_the_keyboard() {
        let mut r = Rig::new();
        enumerate(&mut r);
        // A request the keyboard does not know stalls: the ED halts.
        let (_, codes) = r.control(5, [0x40, 0x55, 0, 0, 0, 0, 0, 0], &[]);
        assert_eq!(codes, vec![cc::NO_ERROR, cc::STALL]);
        assert_eq!(get32(&r.ram, CONTROL_ED + 8) & 1, 1, "halted");
        // Nobody at address 9.
        let (_, codes) = r.control(9, [0x80, 6, 0, 1, 0, 0, 18, 0], &[]);
        assert_eq!(codes[0], cc::NOT_RESPONDING);
    }

    #[test]
    fn interrupt_tds_carry_keyboard_reports_and_retire_through_the_done_queue() {
        let mut r = Rig::new();
        enumerate(&mut r);
        // Let the enumeration's TDs be written back, then start afresh.
        r.o.write(0x0C, int::WDH);
        r.frames(1);
        r.o.write(0x0C, int::WDH);
        put32(&mut r.ram, HCCA + 0x84, 0);
        // Every frame's interrupt list starts at the keyboard's endpoint 1.
        let first = r.blank_td();
        r.ed(INTERRUPT_ED, 5, 1, 8, first);
        for k in 0..32 {
            put32(&mut r.ram, HCCA + 4 * k, INTERRUPT_ED);
        }
        let buf = r.next_buf;
        let tail = r.fill_td(first, 2, None, 8, &[], true);
        r.set_tail(INTERRUPT_ED, tail);
        r.o.write(0x04, HCFS_OPERATIONAL | PLE);
        // Nothing to report: the device NAKs and the TD stays queued.
        r.frames(5);
        assert_eq!(get32(&r.ram, INTERRUPT_ED + 8) & !0xF, first);
        r.o.devices[0].as_mut().unwrap().type_text("a");
        r.frames(1);
        assert_eq!(
            &r.ram[buf as usize..buf as usize + 8],
            &[0, 0, 4, 0, 0, 0, 0, 0]
        );
        assert_eq!(get32(&r.ram, first) >> 28, cc::NO_ERROR);
        // The ED moved on with the data toggle carried (1 after DATA0).
        assert_eq!(get32(&r.ram, INTERRUPT_ED + 8), tail | 2);
        // DI 0: the done queue is written at the end of the frame.
        assert_eq!(get32(&r.ram, HCCA + 0x84) & !1, first);
        assert_ne!(r.o.read(0x0C) & int::WDH, 0);
        assert!(r.o.irq());
        // Short packet without buffer rounding: DataUnderrun, ED halted.
        // (With a maximum packet of 16 the 8-byte report is short; with 8
        // it would be a full packet and the TD would wait for more.)
        put32(&mut r.ram, INTERRUPT_ED, 5 | 1 << 7 | 1 << 13 | 16 << 16);
        let next = r.fill_td(tail, 2, None, 16, &[], false);
        r.set_tail(INTERRUPT_ED, next);
        r.frames(1);
        assert_eq!(get32(&r.ram, tail) >> 28, cc::DATA_UNDERRUN);
        assert_eq!(get32(&r.ram, INTERRUPT_ED + 8) & 1, 1);
    }

    #[test]
    fn mouse_reports_arrive_through_an_interrupt_endpoint() {
        let mut r = Rig::new();
        r.o.write(0x58, 1 << 4);
        r.frames(11);
        let m = r.o.devices[1].as_mut().unwrap();
        m.address = 3;
        m.configuration = 1;
        m.move_mouse(10, -4, 0);
        let first = r.blank_td();
        r.ed(INTERRUPT_ED, 3, 1, 4, first);
        for k in 0..32 {
            put32(&mut r.ram, HCCA + 4 * k, INTERRUPT_ED);
        }
        let buf = r.next_buf;
        let tail = r.fill_td(first, 2, None, 4, &[], true);
        r.set_tail(INTERRUPT_ED, tail);
        r.o.write(0x04, HCFS_OPERATIONAL | PLE);
        r.frames(1);
        assert_eq!(&r.ram[buf as usize..buf as usize + 4], &[0, 10, 0xFC, 0]);
        // Four bytes of four (the report protocol's wheel the fourth): the
        // buffer is full, no error, CBP 0.
        assert_eq!(get32(&r.ram, first) >> 28, cc::NO_ERROR);
        assert_eq!(get32(&r.ram, first + 4), 0);
    }
}
