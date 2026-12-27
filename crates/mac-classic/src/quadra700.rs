//! Macintosh Quadra 700: 68040 at 25 MHz (FPU built in), 32-bit physical map,
//! VIA1, VIA2, SCC, an NCR 53C96 SCSI controller, ASC, SWIM (IWM), ADB, DAFB
//! on-board video and NuBus slots $D and $E.
//!
//! Physical map (32-bit, as far as the ROM has been seen to use it): RAM at
//! $0000_0000 (the ROM is overlaid there at reset), ROM at $4000_0000, I/O at
//! $50F0_0000 decoded on the low 18 address bits, the DAFB video registers at
//! $F980_0000 and its frame buffer at $F900_0000, NuBus super slots at
//! $s000_0000 and standard slots at $Fs00_0000.
//!
//! What the machine does and what was found on the way is in
//! `docs/quadra-700.md`.
//!
//! The file is split by concern: `bus` is the memory map and the devices on
//! it (`QuadraBus`), `accel` plans the QuickDraw fast path (pure functions
//! over a port and a screen), and this file is the machine: stepping, the
//! high-level emulation hooks, floppies, SCSI mounts, PRAM, save states.

use crate::media68k::{FloppyBay, Guest68k};
use mac_core::colorfb::ColorFrame;
use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_cpu_68k::fpu::Fpu;
use mac_cpu_68k::{Bus, Cpu, Variant};
use mac_devices::asc::Asc;
use mac_devices::dafb::Dafb;
use mac_devices::egret::PowerRequest;
use mac_devices::ncr53c96::Ncr53c96;
use mac_devices::nubus::NubusSlots;
use mac_devices::via6522::{IRQ_CA1, IRQ_CA2, IRQ_CB1, IRQ_CB2};
use mac_devices::{AdbTransceiver, Iwm, Ncr5380, Rtc, Scc, Via6522};

/// The `.Sony` driver drive numbers for the internal and external floppy.
const INT_DRIVE: u16 = 1;
const EXT_DRIVE: u16 = 2;
/// Bodies of the ROM driver's Prime and Control and their common completion
/// (D0 = result), as 24-bit offsets of the ROM at `$4080_0000`: each entry
/// stub in the driver header is a patch vector and the body starts 6 bytes
/// after it.
/// The ROM (`Quadra700-900_420DBFF3`) the `.Sony` and QuickDraw hook
/// addresses were found in.
const HLE_ROM: u32 = 0x420D_BFF3;
/// The Quadra 650/800 ROM (`F1ACAD13`, version 23F2): its `.Sony` driver and
/// QuickDraw rectangle entries are the same bytes at the same offsets.
const WOMBAT_HLE_ROM: u32 = 0xF1AC_AD13;
/// The Quadra 950's ROM (`3DC27823`): the same `.Sony` driver and QuickDraw
/// entries at the same offsets as `420DBFF3`.
const Q950_HLE_ROM: u32 = 0x3DC2_7823;
const SONY_PRIME: u32 = 0x86_CE98;
const SONY_CONTROL: u32 = 0x86_CBBE;
const SONY_EPILOGUE: u32 = 0x86_CF54;
/// Frames a requested eject waits for the guest before the disk is forced out.
const EJECT_PATIENCE: u32 = 90;
/// Frames a swapped-out drive stays empty before the new disk goes in.
const SWAP_GAP: u32 = 30;
/// The SuperDrive reads 400K, 800K and 1.44 MB disks.
const MAX_FLOPPY: usize = 1_474_560;

/// The ROM's PRAM routine for Egret machines ($40815204) builds a request block
/// and issues the Egret trap ($A092) at this address; see `serve_egret_pram`.
const EGRET_PRAM_TRAP: u32 = 0x4081_524E;

fn no_fault_tops() -> [bool; 256] {
    [false; 256]
}

/// 25 MHz processor clock.
pub const QUADRA_HZ: u32 = 25_000_000;
/// The Quadra 950's processor clock.
pub const QUADRA_950_HZ: u32 = 33_000_000;
/// The peripherals are timed in 7.8336 MHz units (the VIA/SCC/ADB clock).
const DEV_HZ: u64 = 7_833_600;
/// The core counts 68020-style cycles; a 68040 retires most instructions in
/// one to three clocks, so this many core cycles pass per clock tick.
const CYCLES_PER_CLOCK: u32 = 3;

const PB_RTC_DATA: u8 = 0x01;
const PB_RTC_CLK: u8 = 0x02;
const PB_RTC_ENB: u8 = 0x04;

/// Where the DAFB frame buffer and registers are.
pub const DAFB_VRAM: u32 = 0xF900_0000;
pub const DAFB_REGS: u32 = 0xF980_0000;
/// Size of the on-board video RAM (2 MB: 640x480 at 24 bits needs 1.2 MB).
pub const VRAM_BYTES: usize = 0x20_0000;

mod accel;
mod bus;
#[cfg(test)]
mod tests;

/// A NuBus card in a save state: its slot, its name and its own state.
type SavedCard = (u8, String, Vec<u8>);

mod wombat;

pub use accel::*;
pub use bus::*;
pub use wombat::*;

/// Version 4 added the Quadra 900's SWIM IOP, its firmware model and
/// Egret's one-second mode; states of version 3 do not load.
const STATE_MAGIC: &[u8; 8] = b"QD700SV6";

/// Parameter RAM byte with the Memory control panel's flags.
pub const PRAM_MM_FLAGS: usize = 0x8A;
/// The bits of [`PRAM_MM_FLAGS`] that select 32-bit addressing at the next
/// start-up (System 7 sets and clears both together).
pub const PRAM_32BIT: u8 = 0x05;

/// Cheap identity of a ROM image.
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter().enumerate().fold(rom.len() as u32, |a, (i, &b)| {
        a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
    })
}

/// The Quadra 700.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Quadra700 {
    pub cpu: Cpu,
    pub bus: QuadraBus,
    /// Clock ticks into the current frame.
    frame_pos: u32,
    /// A NuBus video card is the main display (the on-board DAFB then senses no
    /// monitor).
    #[serde(default)]
    pub card_is_main: bool,
    /// A frame boundary passed in the last `step`.
    frame_done: bool,
    dev_accum: u64,
    second_accum: u32,
    pub frames: u64,
    /// The Mac OS switched the machine off (Quadra 900: Egret's power-down
    /// command at the end of Shut Down); the processor no longer runs.
    #[serde(default)]
    pub powered_off: bool,
    /// Restarts Egret carried out (pseudo command `$11`).
    #[serde(default)]
    pub restarts: u32,
    #[serde(skip)]
    audio: Vec<i16>,
    /// SCSI volumes the boot left unmounted: 0 waiting for the Finder, 1 mount
    /// at the next event call, 2 done, 3 waiting to retry, 4 restarted
    /// (waiting for the old Finder's name to leave low memory, then 0).
    #[serde(default)]
    scsi_mount: u8,
    /// `bus.resets` when last looked at.
    #[serde(default)]
    resets_seen: u32,
    #[serde(default)]
    scsi_mount_wait: u32,
    #[serde(default)]
    scsi_mount_passes: u32,
    /// Results of the delayed `_MountVol` calls (drive, error), diagnostics.
    #[serde(skip)]
    pub mount_log: Vec<(u16, i32)>,
    /// A second floppy waiting for the Finder (see `queue_floppy2`).
    #[serde(default)]
    pending_floppy2: Option<Vec<u8>>,
    /// A disk for the internal drive waiting for the Finder (see
    /// `queue_floppy`; not in save states).
    #[serde(skip)]
    pending_floppy1: Option<Vec<u8>>,
    /// A drive whose disk is to be ejected at the next event call.
    #[serde(default)]
    pending_eject: Option<u16>,
    #[serde(default)]
    eject_wait: u32,
    /// A disk to insert once its drive has been empty for a while.
    #[serde(default)]
    pending_swap: Option<(u8, Vec<u8>, u32)>,
    /// Disks that left a drive, for write-back.
    #[serde(skip)]
    ejected: [Option<Vec<u8>>; 2],
    /// 512-byte sectors moved by the floppy driver: `[drive][read, write]`.
    #[serde(skip)]
    pub fd_io: [[u64; 2]; 2],
    /// The video card's 2D engine draws the QuickDraw rectangle calls it can
    /// take exactly ([`rect_plan`]); off = every call runs in QuickDraw.
    #[serde(skip, default = "accel_default")]
    pub accel: bool,
    #[serde(skip)]
    pub accel_stats: AccelStats,
    /// The fast path hid the cursor for the rectangle call it is about to
    /// draw (the stack pointer of that call): show it again afterwards.
    #[serde(skip)]
    accel_hid_cursor: Option<u32>,
    /// How many times faster than the real 25 MHz the processor runs (1 =
    /// authentic). Timers, the 60 Hz tick, sound and the clock keep real
    /// time; only the instructions per emulated second change.
    #[serde(skip, default = "one")]
    pub cpu_boost: u32,
    #[serde(skip)]
    boost_rem: u32,
    /// Where `_ScrollRect` and `_CopyBits` lead at the moment (masked like
    /// the program counter is compared: 24 bits unless the system runs with
    /// 32-bit addressing); a mask of 0 = not known yet.
    #[serde(skip)]
    qd_scroll_pc: u32,
    #[serde(skip)]
    qd_copy_pc: u32,
    #[serde(skip)]
    qd_trap_mask: u32,
    /// The host's network behind the Quadra 650/800's Ethernet, when it is
    /// connected (frames move once a frame). Without it the frames the Mac
    /// sends are lost, as with no cable.
    #[serde(skip)]
    pub nat: Option<mac_devices::slirp::Nat>,
}

fn one() -> u32 {
    1
}

fn accel_default() -> bool {
    true
}

/// A screen as QuickDraw has it (`Quadra700::main_screen`): the driver's
/// reference number, `baseAddr`, `rowBytes`, `pixelSize`.
pub type ScreenInfo = (i16, u32, u16, u16);

/// An argument of a Display Manager call made in the guest
/// (`Quadra700::guest_display_call`).
#[derive(Clone, Copy)]
enum DmArg {
    /// The main screen's `GDHandle` (low memory `MainDevice`).
    MainDevice,
    /// A long word.
    Long(u32),
    /// The address of a long word holding this value.
    Pointer(u32),
}

impl Quadra700 {
    pub fn new(rom: Vec<u8>, ram: usize) -> Self {
        Self::with_model(rom, ram, false)
    }

    /// A Macintosh Quadra 900 (same ROM, IIci-style I/O map, no on-board video).
    pub fn new_quadra900(rom: Vec<u8>, ram: usize) -> Self {
        Self::with_model(rom, ram, true)
    }

    /// Whether this is the Quadra 900 (or the 950, on the same board).
    pub fn is_quadra900(&self) -> bool {
        self.bus.q900
    }

    /// A Macintosh Quadra 950: the Quadra 900's board at 33 MHz, with its
    /// own board ID, for its own ROM (`3DC27823`, which tells it from the
    /// 900 by that ID; docs/quadra-900.md).
    pub fn new_quadra950(rom: Vec<u8>, ram: usize) -> Self {
        let mut bus = QuadraBus::with_model(rom, ram, true);
        bus.q950 = true;
        Self::with_bus(bus)
    }

    /// Whether this is the Quadra 950.
    pub fn is_quadra950(&self) -> bool {
        self.bus.q950
    }

    /// A Macintosh Quadra 650 or 800 (the Wombat board: `wombat.rs`).
    pub fn new_wombat(rom: Vec<u8>, ram: usize, model: Wombat) -> Self {
        Self::with_bus(QuadraBus::with_wombat(rom, ram, model))
    }

    /// The machine on the Wombat board, `None` on the Quadra 700 and 900.
    pub fn wombat(&self) -> Option<Wombat> {
        self.bus.wombat.model
    }

    /// The processor clock: 25 MHz on the Quadra 700 and 900, the model's
    /// own on the Wombat board ([`Wombat::hz`]).
    pub fn hz(&self) -> u32 {
        match self.bus.wombat.model {
            Some(m) => m.hz(),
            None if self.bus.q950 => QUADRA_950_HZ,
            None => QUADRA_HZ,
        }
    }

    fn frame_cycles(&self) -> u32 {
        self.hz() / 60
    }

    fn with_model(rom: Vec<u8>, ram: usize, q900: bool) -> Self {
        Self::with_bus(QuadraBus::with_model(rom, ram, q900))
    }

    fn with_bus(bus: QuadraBus) -> Self {
        let mut cpu = Cpu::with_variant(Variant::M68040);
        // The Centris 610's 68LC040 has no FPU: its opcodes take the F-line
        // trap that the OS's emulator handles.
        if bus.wombat.model.is_none_or(Wombat::has_fpu) {
            cpu.fpu = Fpu::attached();
        }
        let mut m = Quadra700 {
            cpu,
            bus,
            frame_pos: 0,
            frame_done: false,
            card_is_main: false,
            dev_accum: 0,
            second_accum: 0,
            frames: 0,
            powered_off: false,
            restarts: 0,
            audio: Vec::new(),
            scsi_mount: 0,
            scsi_mount_wait: 0,
            scsi_mount_passes: 0,
            resets_seen: 0,
            mount_log: Vec::new(),
            pending_floppy2: None,
            pending_floppy1: None,
            pending_eject: None,
            eject_wait: 0,
            pending_swap: None,
            ejected: [None, None],
            fd_io: [[0; 2]; 2],
            accel: true,
            accel_stats: AccelStats::default(),
            accel_hid_cursor: None,
            cpu_boost: 1,
            boost_rem: 0,
            qd_scroll_pc: 0,
            qd_copy_pc: 0,
            qd_trap_mask: 0,
            nat: None,
        };
        Machine::reset(&mut m);
        m
    }

    /// The ROM is the one the driver and QuickDraw hooks belong to (see
    /// [`crate::media68k::rom_id`]). With any other ROM the guest's own code
    /// runs. (The ScrollRect and CopyBits hooks are found through the trap
    /// table at run time and do not depend on the ROM.)
    fn hle(&self) -> bool {
        matches!(
            crate::media68k::rom_id(&self.bus.rom),
            HLE_ROM | WOMBAT_HLE_ROM | Q950_HLE_ROM
        )
    }

    /// Whether the floppy driver hooks (HLE) are in force: they are tied to
    /// one ROM, and with any other the driver runs as it is (for the
    /// desktop's debug console).
    pub fn hle_active(&self) -> bool {
        self.hle()
    }

    /// Run one instruction and advance the peripherals; returns clock ticks.
    pub fn step(&mut self) -> u32 {
        if self.powered_off {
            // Nothing runs; the frames still pass for the frontend.
            self.frames += 1;
            self.frame_done = true;
            return self.frame_cycles();
        }
        self.bus.cur_pc = self.cpu.pc;
        if std::mem::take(&mut self.bus.iwm_touched) {
            self.refresh_sony_drive();
        }
        if self.accel && self.qd_trap_mask != 0 {
            let pc = self.cpu.pc & self.qd_trap_mask;
            if pc == self.qd_scroll_pc {
                self.accel_scroll();
            } else if pc == self.qd_copy_pc {
                self.accel_copy();
            }
        }
        if matches!(self.cpu.pc >> 24, 0 | 0x40) {
            match self.cpu.pc & 0xFF_FFFF {
                SONY_PRIME if self.hle() && self.sony_serves_drive() => self.serve_sony_prime(),
                SONY_CONTROL if self.hle() => self.serve_sony_control(),
                QD_PAINT_RECT if self.accel && self.hle() => self.accel_rect(RectOp::Paint),
                QD_ERASE_RECT if self.accel && self.hle() => self.accel_rect(RectOp::Erase),
                QD_INVERT_RECT if self.accel && self.hle() => self.accel_rect(RectOp::Invert),
                QD_FILL_RECT if self.accel && self.hle() => self.accel_rect(RectOp::Fill),
                _ => {}
            }
        }
        if self.pending_eject.is_some() && self.at_event_call() {
            if let Some(drive) = self.pending_eject.take() {
                self.run_eject(drive);
            }
        }
        if self.bus.q900 && self.cpu.pc == EGRET_PRAM_TRAP {
            self.serve_egret_pram();
        }
        if self.scsi_mount == 1 && self.at_event_call() {
            // One drive per pass: the Finder is busy with each new volume
            // (its Desktop files) for a while.
            if let Some(&drive) = self.unmounted_fixed_drives().first() {
                self.protect_cd_drive(drive);
                let r = self.post_disk_event(drive);
                self.mount_log.push((drive, r));
            }
            self.scsi_mount_passes += 1;
            // A drive that failed (another mount was still settling) gets
            // another try a few seconds later.
            let left_drives = self.unmounted_fixed_drives();
            self.mount_log.push((0xFFFF, left_drives.len() as i32));
            let left = !left_drives.is_empty();
            if left && self.scsi_mount_passes < 8 {
                self.scsi_mount = 3;
                self.scsi_mount_wait = 0;
            } else {
                self.scsi_mount = 2;
            }
        }
        let core = self.cpu.step(&mut self.bus);
        if self.bus.q900 {
            self.serve_iops();
            match self.bus.egret.take_power_request() {
                Some(PowerRequest::Off) => self.powered_off = true,
                Some(PowerRequest::Restart) => {
                    // Egret pulls the reset line: the processor starts over
                    // at the reset vector; RAM and PRAM keep their contents.
                    self.restarts += 1;
                    Machine::reset(self);
                    return 1;
                }
                None => {}
            }
        }
        let c = if self.cpu_boost <= 1 {
            (core / CYCLES_PER_CLOCK).max(1)
        } else {
            // A faster processor: the same instruction takes a fraction of
            // the machine's clock ticks (the remainder is carried over, so
            // an instruction may advance the devices by nothing).
            let div = CYCLES_PER_CLOCK * self.cpu_boost;
            self.boost_rem += core;
            let c = self.boost_rem / div;
            self.boost_rem %= div;
            c
        };
        let hz = self.hz();
        self.dev_accum += u64::from(c) * DEV_HZ;
        let d = (self.dev_accum / u64::from(hz)) as u32;
        self.dev_accum %= u64::from(hz);
        if d > 0 {
            self.bus.via.advance(d);
            self.bus.via2.advance(d);
            // The Wombat board's pseudo-VIA2 has no timer to make the tick.
            if self.bus.is_wombat() {
                let irq = self.bus.wombat.sonic.irq();
                self.bus.wombat.sonic.advance(d, DEV_HZ);
                if self.bus.wombat.sonic.irq() != irq {
                    self.bus.sync_slot_irq();
                }
            } else {
                self.bus.sync_via2_pb7();
            }
            self.bus.advance_adb(d);
            self.bus.scc.advance(d);
            self.bus.asc.tick(d);
            self.bus.sync_asc_irq();
        }
        self.second_accum += c;
        if self.second_accum >= hz {
            self.second_accum -= hz;
            self.bus.rtc.tick_second();
            if self.bus.q900 {
                // Egret's one-second packet carries the tick on the Quadra 900.
                self.bus.egret.second();
            } else {
                self.bus.via.raise(IRQ_CA2);
            }
        }
        self.frame_pos += c;
        if self.frame_pos >= hz / 60 {
            self.frame_pos -= hz / 60;
            self.vblank();
            for (l, r) in self.bus.asc.take_samples() {
                self.audio.push(((i32::from(l) + i32::from(r)) / 2) as i16);
            }
            self.frame_done = true;
            // Two seconds after the Finder starts, mount the SCSI volumes the
            // boot left alone; again after each restart, whose System leaves
            // the same ones (it was once per machine, as on the IIci: after a
            // Restart a second SCSI disk was gone). At the restart's RESET
            // the old Finder's `CurApName` is still in RAM until the ROM
            // rewrites low memory.
            if self.bus.resets != self.resets_seen {
                self.resets_seen = self.bus.resets;
                if self.scsi_mount != 0 {
                    self.scsi_mount = 4;
                }
            }
            if self.scsi_mount == 4 && !self.finder_running() {
                self.scsi_mount = 0;
                self.scsi_mount_wait = 0;
                self.scsi_mount_passes = 0;
            }
            if self.scsi_mount == 0 && self.frames.is_multiple_of(30) && self.finder_running() {
                self.scsi_mount_wait += 30;
                if self.scsi_mount_wait >= 120 {
                    self.scsi_mount = 1;
                }
            } else if self.scsi_mount == 3 {
                self.scsi_mount_wait += 1;
                if self.scsi_mount_wait >= 240 {
                    self.scsi_mount = 1;
                }
            }
        }
        self.cpu.set_ipl(self.bus.ipl());
        c
    }

    /// Replace the machine with a state from [`Quadra700::save_state`] (same ROM).
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        mac_core::state::strip_magic(data, STATE_MAGIC)?;
        if data.len() < 12 {
            return Err("damaged state: truncated".into());
        }
        let sum = u32::from_le_bytes(data[8..12].try_into().expect("4 bytes"));
        if sum != rom_sum(&self.bus.rom) {
            return Err("the state was saved with a different ROM".into());
        }
        if data.len() < 16 {
            return Err("damaged state: truncated".into());
        }
        let n = u32::from_le_bytes(data[12..16].try_into().expect("4 bytes")) as usize;
        let body = data.get(16..16 + n).ok_or("damaged state: truncated")?;
        let (cards, rest): (Vec<SavedCard>, &[u8]) = postcard::take_from_bytes(&data[16 + n..])
            .map_err(|e| format!("damaged state: {e}"))?;
        // The Wombat board's registers follow the cards; a Quadra 700 or 900
        // state ends there.
        let wombat = if rest.is_empty() {
            WombatState::new(None)
        } else {
            postcard::from_bytes(rest).map_err(|e| format!("damaged state: {e}"))?
        };
        if wombat.model != self.bus.wombat.model {
            return Err("the state was saved on another model".into());
        }
        let mut new: Quadra700 =
            postcard::from_bytes(body).map_err(|e| format!("damaged state: {e}"))?;
        // (The Quadra 700 and 900 share a ROM.)
        if new.bus.q900 != self.bus.q900 {
            let name = |q900| if q900 { "Quadra 900" } else { "Quadra 700" };
            return Err(mac_core::state::wrong_machine(
                name(new.bus.q900),
                name(self.bus.q900),
            ));
        }
        new.bus.wombat = wombat;
        new.bus.q950 = self.bus.q950;
        new.bus.set_dafb_version();
        new.bus.rom = std::mem::take(&mut self.bus.rom);
        let mut slots = mac_devices::nubus::NubusSlots::new();
        for (slot, kind, bytes) in &cards {
            if !mac_devices::nubus::is_video_card(kind) {
                return Err(format!("unknown NuBus card {kind}"));
            }
            let card = mac_devices::nubus::VideoCard::from_state(bytes)
                .ok_or("damaged state: NuBus card")?;
            if !slots.install(*slot, Box::new(card)) {
                return Err("damaged state: NuBus slot".into());
            }
        }
        new.bus.nubus = slots;
        new.accel = self.accel;
        // The host's network stays connected across a load.
        new.nat = self.nat.take();
        new.accel_stats = self.accel_stats;
        new.cpu_boost = self.cpu_boost;
        // A state from a build that kept the traditional PRAM bytes at $00.
        mac_devices::rtc::migrate_pram(&mut new.bus.rtc.pram);
        new.bus.dafb.refresh_view();
        *self = new;
        Ok(())
    }

    /// The whole machine (CPU, RAM, devices, disks, video RAM) as bytes.
    pub fn save_state(&self) -> Vec<u8> {
        let body = postcard::to_stdvec(self).expect("state serializes");
        let cards: Vec<SavedCard> = self
            .bus
            .nubus
            .iter()
            .filter(|(_, c)| !c.kind().is_empty())
            .map(|(slot, c)| (slot, c.kind().to_string(), c.save_state()))
            .collect();
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend(body);
        out.extend(postcard::to_stdvec(&cards).expect("cards serialize"));
        if self.bus.is_wombat() {
            out.extend(postcard::to_stdvec(&self.bus.wombat).expect("board serializes"));
        }
        out
    }

    // ---- the calls the desktop frontend makes of every machine ------------

    pub fn pram(&self) -> &[u8; 256] {
        &self.bus.rtc.pram
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.bus.rtc.pram = *pram;
    }

    /// Start from the disk at SCSI `id` (the Startup Disk control panel's
    /// choice, made from outside): the record goes into PRAM when the ROM
    /// first asks for it ([`mac_devices::rtc::Rtc::startup_record`]).
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        self.bus.rtc.startup_record = Some(mac_devices::rtc::startup_record_for_scsi(id));
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.bus.rtc.seconds = (unix_secs + 2_082_844_800) as u32;
    }

    pub fn mouse_rearm(&mut self) {
        self.bus.adb.mouse_rearm();
    }

    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.scsi.attach_disk(id, image);
    }

    pub fn fault(&self) -> Option<&'static str> {
        self.cpu
            .halted
            .then_some("the processor halted after a double bus or address error")
    }

    /// Physical address of a supervisor logical address (the OS heap is
    /// mapped by the ROM's page tables).
    fn tr(&mut self, a: u32) -> u32 {
        if !self.cpu.mmu.active {
            return a;
        }
        let (sr, w) = self.cpu.mmu.test(&mut self.bus, a, 5, false);
        if sr & 1 != 0 {
            w.phys
        } else {
            a
        }
    }

    fn lm8(&mut self, a: u32) -> u8 {
        let p = self.tr(a);
        self.bus.ram.get(p as usize).copied().unwrap_or(0)
    }

    fn lm16(&mut self, a: u32) -> u16 {
        u16::from(self.lm8(a)) << 8 | u16::from(self.lm8(a.wrapping_add(1)))
    }

    fn lm32(&mut self, a: u32) -> u32 {
        u32::from(self.lm16(a)) << 16 | u32::from(self.lm16(a.wrapping_add(2)))
    }

    fn sm8(&mut self, a: u32, v: u8) {
        let p = self.tr(a);
        if let Some(b) = self.bus.ram.get_mut(p as usize) {
            *b = v;
        }
    }

    fn sm16(&mut self, a: u32, v: u16) {
        self.sm8(a, (v >> 8) as u8);
        self.sm8(a.wrapping_add(1), v as u8);
    }

    fn sm32(&mut self, a: u32, v: u32) {
        self.sm16(a, (v >> 16) as u16);
        self.sm16(a.wrapping_add(2), v as u16);
    }

    /// The program is about to call `_GetNextEvent` / `_WaitNextEvent`: the
    /// Toolbox is idle, so a trap can be run from outside.
    fn at_event_call(&mut self) -> bool {
        use mac_cpu_68k::Bus;
        matches!(
            self.bus.read16(self.cpu.pc),
            0xA860 | 0xA970 | 0xA030 | 0xA031
        )
    }

    /// Step until the program is about to ask for an event (`_GetNextEvent`,
    /// `_WaitNextEvent`, `_OSEventAvail`, `_GetOSEvent`); false when `max`
    /// instructions pass without that.
    pub fn step_to_event_call(&mut self, max: u32) -> bool {
        use mac_cpu_68k::Bus;
        for _ in 0..max {
            if matches!(
                self.bus.read16(self.cpu.pc),
                0xA860 | 0xA970 | 0xA030 | 0xA031
            ) {
                return true;
            }
            self.step();
        }
        false
    }

    /// Run an OS trap from outside the program with an I/O parameter block
    /// whose `ioVRefNum` is `vref`; the interrupted state is restored.
    fn run_trap(&mut self, trap: u16, vref: u16) -> i32 {
        self.run_trap_stub(trap, 0, 0, vref, true)
    }

    /// Execute the trap instruction itself (so the OS dispatcher does its own
    /// bookkeeping) from a two-word stub above the stack, with an I/O parameter
    /// block whose `ioVRefNum` is `vref` (or, without `param`, with A0 and D0
    /// as given), then return D0. The interrupted state is restored.
    fn run_trap_stub(&mut self, trap: u16, a0: u32, d0: u32, vref: u16, param: bool) -> i32 {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(96);
        for i in 0..96 {
            self.sm8(base + i, 0);
        }
        self.sm32(base, SENTINEL);
        self.sm16(base + 88, trap);
        self.sm16(base + 90, 0x4E75);
        self.cpu.a[7] = base;
        if param {
            self.sm16(base + 4 + 22, vref);
            self.cpu.a[0] = base + 4;
            self.cpu.d[0] = 0;
        } else {
            self.cpu.a[0] = a0;
            self.cpu.d[0] = d0;
        }
        self.cpu.pc = base + 88;
        for _ in 0..4_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i32;
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        result
    }

    /// `_ReadXPRam` / `_WriteXPRam` run in the guest, the way a control panel
    /// does it: `buf.len()` bytes (at most 64) of parameter RAM from `addr`
    /// go through the ROM's own clock-chip code. Steps to the program's next
    /// event call first (at most `max` instructions); `None` when it never
    /// comes, otherwise the trap's result (0 = `noErr`).
    pub fn guest_xpram(&mut self, write: bool, addr: u8, buf: &mut [u8], max: u32) -> Option<i32> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        assert!(buf.len() <= 64, "at most 64 bytes of parameter RAM a call");
        if !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(96);
        self.sm32(base, SENTINEL);
        for (i, &b) in buf.iter().enumerate() {
            self.sm8(base + 8 + i as u32, if write { b } else { 0 });
        }
        self.sm16(base + 88, if write { 0xA052 } else { 0xA051 });
        self.sm16(base + 90, 0x4E75);
        self.cpu.a[7] = base;
        self.cpu.a[0] = base + 8;
        self.cpu.d[0] = (buf.len() as u32) << 16 | u32::from(addr);
        self.cpu.pc = base + 88;
        for _ in 0..4_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i32;
        if !write {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = self.lm8(base + 8 + i as u32);
            }
        }
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some(result)
    }

    /// `_Gestalt` run in the guest, as a program asks it: the selector's
    /// answer (A0) and the trap's result (D0, 0 = `noErr`). Steps to the
    /// program's next event call first (at most `max` instructions); `None`
    /// when it never comes.
    pub fn guest_gestalt(&mut self, selector: u32, max: u32) -> Option<(i32, u32)> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(16);
        self.sm32(base, SENTINEL);
        self.sm16(base + 8, 0xA1AD);
        self.sm16(base + 10, 0x4E75);
        self.cpu.a[7] = base;
        self.cpu.d[0] = selector;
        self.cpu.pc = base + 8;
        for _ in 0..4_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let answer = (self.cpu.d[0] as i32, self.cpu.a[0]);
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some(answer)
    }

    /// The video driver's GetDefaultMode / SetDefaultMode (Status / Control
    /// code 9) run in the guest on the main screen's driver, the way the
    /// Monitors control panel picks a monitor setting: `set` is the spID of
    /// the video sResource to start with from now on. Returns the trap's
    /// result and the spID the driver reports afterwards; `None` when the
    /// program makes no event call within `max` instructions.
    pub fn guest_video_default(&mut self, set: Option<u8>, max: u32) -> Option<(i32, u8)> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if !self.step_to_event_call(max) {
            return None;
        }
        let refnum = self.main_screen().0;
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(128);
        let call = |m: &mut Self, trap: u16, value: u8| -> (i32, u8) {
            for i in 0..128 {
                m.sm8(base + i, 0);
            }
            m.sm32(base, SENTINEL);
            // The parameter block at base + 4: ioCRefNum, csCode, csParam ->
            // a VDDefModeRec (csID, filler) at base + 100.
            m.sm16(base + 4 + 24, refnum as u16);
            m.sm16(base + 4 + 26, 9);
            m.sm32(base + 4 + 28, base + 100);
            m.sm8(base + 100, value);
            m.sm16(base + 120, trap);
            m.sm16(base + 122, 0x4E75);
            m.cpu.a[7] = base;
            m.cpu.a[0] = base + 4;
            m.cpu.pc = base + 120;
            for _ in 0..4_000_000 {
                if m.cpu.pc == SENTINEL {
                    break;
                }
                m.step();
            }
            (m.cpu.d[0] as i16 as i32, m.lm8(base + 100))
        };
        let mut result = 0;
        if let Some(id) = set {
            result = call(self, 0xA004, id).0; // _Control
        }
        let (r, id) = call(self, 0xA005, 0); // _Status
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some((if result != 0 { result } else { r }, id))
    }

    /// A Control (`control`) or Status call with `code` run in the guest on
    /// the main screen's driver, through the Device Manager as a program
    /// would make it: the csParam record is `param` (up to 32 bytes, the
    /// rest zero), with 64 zero bytes after it that a pointer in the record
    /// may name by its offset (see `block`). Returns the trap's result, the
    /// record's 32 bytes and the block's 64 afterwards; `None` when the
    /// program makes no event call within `max` instructions.
    ///
    /// `block`: where in the record to put the address of the 64-byte block
    /// (`cscGetVideoParameters`' csVPBlockPtr is at offset 6).
    pub fn guest_video_call(
        &mut self,
        control: bool,
        code: u16,
        param: &[u8],
        block: Option<usize>,
        max: u32,
    ) -> Option<(i32, [u8; 32], [u8; 64])> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if param.len() > 32 || !self.step_to_event_call(max) {
            return None;
        }
        let refnum = self.main_screen().0;
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(256);
        for i in 0..256 {
            self.sm8(base + i, 0);
        }
        self.sm32(base, SENTINEL);
        // The parameter block at base + 4: ioCRefNum, csCode, csParam -> the
        // record at base + 64, the block at base + 96, the call at base + 200.
        let (record, extra) = (base + 64, base + 96);
        self.sm16(base + 4 + 24, refnum as u16);
        self.sm16(base + 4 + 26, code);
        self.sm32(base + 4 + 28, record);
        for (i, b) in param.iter().enumerate() {
            self.sm8(record + i as u32, *b);
        }
        if let Some(at) = block {
            self.sm32(record + at as u32, extra);
        }
        self.sm16(base + 200, if control { 0xA004 } else { 0xA005 });
        self.sm16(base + 202, 0x4E75);
        self.cpu.a[7] = base;
        self.cpu.a[0] = base + 4;
        self.cpu.pc = base + 200;
        for _ in 0..4_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i16 as i32;
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.lm8(record + i as u32);
        }
        let mut aux = [0u8; 64];
        for (i, b) in aux.iter_mut().enumerate() {
            *b = self.lm8(extra + i as u32);
        }
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some((result, out, aux))
    }

    /// A `_Control` (`control`) or `_Status` call on the driver `refnum`
    /// for its drive `drive` (`ioVRefNum`; 0 for a driver without drives)
    /// run in the guest, the way an application makes it: `param` (at most 22
    /// bytes) goes in the parameter block's `csParam`. Returns the call's
    /// result and `csParam` afterwards; `None` when the program makes no
    /// event call within `max` instructions.
    pub fn guest_driver_call(
        &mut self,
        refnum: i16,
        drive: u16,
        control: bool,
        code: u16,
        param: &[u8],
        max: u32,
    ) -> Option<(i32, [u8; 22])> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if param.len() > 22 || !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(128);
        for i in 0..128 {
            self.sm8(base + i, 0);
        }
        self.sm32(base, SENTINEL);
        // The parameter block at base + 4 (ioCRefNum, csCode, csParam at
        // 24, 26, 28), the call at base + 100.
        let pb = base + 4;
        self.sm16(pb + 22, drive);
        self.sm16(pb + 24, refnum as u16);
        self.sm16(pb + 26, code);
        for (i, b) in param.iter().enumerate() {
            self.sm8(pb + 28 + i as u32, *b);
        }
        self.sm16(base + 100, if control { 0xA004 } else { 0xA005 });
        self.sm16(base + 102, 0x4E75);
        self.cpu.a[7] = base;
        self.cpu.a[0] = pb;
        self.cpu.pc = base + 100;
        for _ in 0..40_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i16 as i32;
        let mut out = [0u8; 22];
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.lm8(pb + 28 + i as u32);
        }
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some((result, out))
    }

    /// A File Manager, Device Manager or Slot Manager call (`trap`, A0 = a
    /// parameter block, D0 = `d0`: the Slot Manager's selector) run in the
    /// guest the way an application makes it, with a
    /// scratch buffer beside the block: `pb` (at most 80 bytes) is the
    /// block, `buf` the buffer's first contents, and `patch` gets the
    /// buffer's address, the block and the buffer to fill in pointers to it.
    /// Returns D0,
    /// the block and the buffer after the call; `None` when the program makes
    /// no event call within `max` instructions or `pb` or `buf` is too large.
    pub fn guest_pb_call(
        &mut self,
        trap: u16,
        d0: u32,
        pb: &[u8],
        buf: &[u8],
        patch: impl FnOnce(u32, &mut [u8], &mut [u8]),
        max: u32,
    ) -> Option<(i32, Vec<u8>, Vec<u8>)> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if pb.len() > 80 || buf.len() > 1600 || !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        // Below the stack: the return address, the block at +4, the call at
        // +88, the buffer at +96.
        let size = 96 + (buf.len() as u32).next_multiple_of(4);
        let base = self.cpu.a[7].wrapping_sub(size + 64) & !3;
        let block = base + 4;
        let at = base + 96;
        let mut pb = pb.to_vec();
        pb.resize(80, 0);
        let mut buf = buf.to_vec();
        patch(at, &mut pb, &mut buf);
        self.sm32(base, SENTINEL);
        for (i, b) in pb.iter().enumerate() {
            self.sm8(block + i as u32, *b);
        }
        self.sm16(base + 88, trap);
        self.sm16(base + 90, 0x4E75);
        for (i, b) in buf.iter().enumerate() {
            self.sm8(at + i as u32, *b);
        }
        self.cpu.a[7] = base;
        self.cpu.a[0] = block;
        self.cpu.d[0] = d0;
        self.cpu.pc = base + 88;
        for _ in 0..40_000_000 {
            if self.cpu.pc == SENTINEL {
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i32;
        let pb_after = (0..80).map(|i| self.lm8(block + i)).collect();
        let buf_after = (0..buf.len() as u32).map(|i| self.lm8(at + i)).collect();
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        Some((result, pb_after, buf_after))
    }

    /// `DMSetDisplayMode` run in the guest on the main screen, as the
    /// Monitors control panel makes it: the Display Manager (System 7.5
    /// and later) switches the screen to display mode `mode` (for the
    /// Anubus display a setting's spID) at depth mode `depth` (`$80` is 1
    /// bit a pixel ... `$85` millions) and has QuickDraw and the desktop
    /// follow. Returns the call's result (0 is `noErr`); `None` when the
    /// program makes no event call within `max` instructions or the call
    /// does not come back within 400 million.
    ///
    /// The call: `DMSetDisplayMode(MainDevice, mode, &depth, 0, nil)`,
    /// `_DisplayDispatch` (`$ABEB`) with selector `$0A11`.
    pub fn guest_set_display_mode(&mut self, mode: u32, depth: u32, max: u32) -> Option<i32> {
        use DmArg::{Long, MainDevice, Pointer};
        self.guest_display_call(
            0x0A11,
            &[MainDevice, Long(mode), Pointer(depth), Long(0), Long(0)],
            max,
        )
    }

    /// `DMSaveScreenPrefs(0, 0, 0)` run in the guest (`_DisplayDispatch`
    /// selector `$0632`): the Display Manager records the screens as they
    /// are for the next start-up, which is what Monitors does after a
    /// change (the driver's `cscSavePreferredConfiguration`, parameter
    /// RAM's start-up screen). Result as [`Self::guest_set_display_mode`].
    pub fn guest_save_screen_prefs(&mut self, max: u32) -> Option<i32> {
        use DmArg::Long;
        self.guest_display_call(0x0632, &[Long(0), Long(0), Long(0)], max)
    }

    /// A Display Manager call with a word result made in the guest at its
    /// next event call: the arguments pushed in order, the selector in D0,
    /// `_DisplayDispatch`. The interrupted state is restored.
    fn guest_display_call(&mut self, selector: u16, args: &[DmArg], max: u32) -> Option<i32> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(256);
        for i in 0..256 {
            self.sm8(base + i, 0);
        }
        self.sm32(base, SENTINEL);
        // Longs the arguments point at from base + 64; the code at + 128.
        let mut vars = base + 64;
        let mut code: Vec<u16> = vec![0x558F]; // subq.l #2,sp: the result
        for arg in args {
            match *arg {
                DmArg::MainDevice => code.extend([0x2F38, 0x08A4]), // move.l $8A4,-(sp)
                DmArg::Long(v) => code.extend([0x2F3C, (v >> 16) as u16, v as u16]),
                DmArg::Pointer(v) => {
                    self.sm32(vars, v);
                    code.extend([0x2F3C, (vars >> 16) as u16, vars as u16]);
                    vars += 4;
                }
            }
        }
        // move.w #selector,d0; _DisplayDispatch; move.w (sp)+,d0; rts
        code.extend([0x303C, selector, 0xABEB, 0x301F, 0x4E75]);
        for (i, w) in code.into_iter().enumerate() {
            self.sm16(base + 128 + 2 * i as u32, w);
        }
        self.cpu.a[7] = base;
        self.cpu.pc = base + 128;
        let mut back = false;
        for _ in 0..400_000_000u32 {
            if self.cpu.pc == SENTINEL {
                back = true;
                break;
            }
            self.step();
        }
        let result = self.cpu.d[0] as i16 as i32;
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        back.then_some(result)
    }

    /// Leave the on-board video's monitor connected beside a video card
    /// (installing a card unplugs it): the Mac then has two screens, and
    /// the picture given here is the on-board one.
    pub fn keep_onboard_video(&mut self) {
        self.card_is_main = false;
        self.bus.dafb.monitor_code = mac_devices::dafb::SENSE_13_RGB;
    }

    /// The screen size a video card with monitor settings starts with at the
    /// next start-up (what the guest chose last).
    pub fn card_selected_size(&self) -> Option<(u32, u32)> {
        self.bus.nubus.video_card()?.1.selected_size()
    }

    /// The program is at the entry of one of the ROM's rectangle traps (the
    /// return address and the Pascal arguments are on the stack). When the
    /// call is one the video card can draw exactly, draw it and return to the
    /// caller; otherwise change nothing and let QuickDraw run.
    fn accel_rect(&mut self, op: RectOp) {
        let Some(screen) = self.accel_screen() else {
            return;
        };
        let sp = self.cpu.a[7];
        let ret = self.lm32(sp);
        let (rect_ptr, pat_ptr, pop) = match op {
            RectOp::Fill => (self.lm32(sp + 8), Some(self.lm32(sp + 4)), 12),
            _ => (self.lm32(sp + 4), None, 8),
        };
        let view = match self.port_view(op, &screen, rect_ptr, pat_ptr) {
            Ok(v) => v,
            Err(why) => return self.accel_rejected(why),
        };
        // Did this very call (same stack frame) come back from the
        // `_HideCursor` we ran for it?
        let hid = self.accel_hid_cursor.take() == Some(self.cpu.a[7]);
        let plan = match rect_plan(op, &view, &screen) {
            Ok(plan) => plan,
            Err(why) => return self.accel_declined(why, hid, pop, ret),
        };
        if let Some(card) = self.bus.nubus.video_card_mut() {
            let mut surface = card.surface();
            match plan {
                RectPlan::Nothing => {}
                RectPlan::Fill(rects, pat, fg, bk, origin) => {
                    for r in &rects {
                        surface.pattern(*r, pat, fg, bk, origin);
                        self.accel_stats.pixels += (r.w * r.h) as u64;
                    }
                    self.accel_stats.fills += 1;
                }
                RectPlan::Invert(rects) => {
                    for r in &rects {
                        surface.invert(*r);
                        self.accel_stats.pixels += (r.w * r.h) as u64;
                    }
                    self.accel_stats.inverts += 1;
                }
            }
        }
        self.accel_return(hid, pop, ret);
    }

    /// A fast path could not take the call. With the cursor on the area
    /// (`Reject::Cursor`) and not yet hidden by us: take the cursor off the
    /// screen the way QuickDraw would, by running the guest's `_HideCursor`
    /// and coming back to this trap entry, which then finds it hidden.
    /// Otherwise the call goes on into QuickDraw; if we had hidden the cursor
    /// for it (not expected: nothing but the cursor changed in between), the
    /// routine is made to return through `_ShowCursor`.
    fn accel_declined(&mut self, why: Reject, hid: bool, pop: u32, ret: u32) {
        if why == Reject::Cursor && !hid {
            if let Some(hide) = self.toolbox_trap(0xA852) {
                let sp = self.cpu.a[7].wrapping_sub(4);
                let entry = self.cpu.pc;
                self.sm32(sp, entry);
                self.cpu.a[7] = sp;
                self.cpu.pc = hide;
                self.accel_hid_cursor = Some(sp.wrapping_add(4));
                return;
            }
        }
        if hid {
            if let Some(show) = self.toolbox_trap(0xA853) {
                let sp = self.cpu.a[7];
                self.accel_return_through(sp, pop, ret, show);
            }
        }
        self.accel_rejected(why);
    }

    /// Return to the caller of a trap the card has drawn, with the arguments
    /// popped as the trap would; through the guest's `_ShowCursor` when the
    /// cursor was hidden for this call.
    fn accel_return(&mut self, hid: bool, pop: u32, ret: u32) {
        let sp = self.cpu.a[7].wrapping_add(pop);
        match hid.then(|| self.toolbox_trap(0xA853)).flatten() {
            Some(show) => {
                self.sm32(sp.wrapping_sub(4), ret);
                self.cpu.a[7] = sp.wrapping_sub(4);
                self.cpu.pc = show;
            }
            None => {
                self.cpu.a[7] = sp;
                self.cpu.pc = ret;
            }
        }
    }

    /// Where a toolbox trap leads (the table at $E00, 1024 entries).
    fn toolbox_trap(&mut self, trap: u16) -> Option<u32> {
        let a = self.lm32(0xE00 + 4 * u32::from(trap & 0x3FF));
        (a != 0).then_some(a)
    }

    /// Make a Pascal routine that was entered with `sp` -> return address,
    /// then `pop - 4` bytes of arguments, return to `via` first and from
    /// there to `ret`: the arguments move down one long word and `ret` takes
    /// the place of the last one, so that after the routine has popped them
    /// `via` (a routine without arguments) finds `ret` as its own return
    /// address.
    fn accel_return_through(&mut self, sp: u32, pop: u32, ret: u32, via: u32) {
        let args = pop - 4;
        let new_sp = sp.wrapping_sub(4);
        // Arguments down by four bytes (lowest first: no overlap problem).
        for i in 0..args {
            let b = self.lm8(sp + 4 + i);
            self.sm8(new_sp + 4 + i, b);
        }
        self.sm32(new_sp, via);
        self.sm32(new_sp + 4 + args, ret);
        self.cpu.a[7] = new_sp;
    }

    fn accel_rejected(&mut self, why: Reject) {
        self.accel_stats.fallbacks += 1;
        self.accel_stats.rejects[why as usize] += 1;
    }

    /// Read what [`rect_plan`] needs from guest memory: the current port
    /// (`thePort`, through A5), its pixel map, regions, pattern and colours,
    /// the rectangle argument and the cursor. Also returns the caller's
    /// return address and the bytes to pop. `None` when a pointer on the way
    /// is nil or the port is not a colour port drawing on the card (checked
    /// first, so that everything else costs nothing).
    fn port_view(
        &mut self,
        op: RectOp,
        screen: &ScreenView,
        rect_ptr: u32,
        pat_ptr: Option<u32>,
    ) -> Result<PortView, Reject> {
        // Handles and pointers carry flag bits in their top byte with 24-bit
        // addressing.
        let mask = if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        };
        let a5 = self.cpu.a[5] & mask;
        let globals = self.lm32(a5) & mask;
        let port = self.lm32(globals) & mask;
        if a5 == 0 || globals == 0 || port == 0 {
            return Err(Reject::NoPort);
        }
        let port_version = self.lm16(port + 6);
        if port_version & 0xC000 != 0xC000 {
            return Err(Reject::NotColourPort);
        }
        let pm_handle = self.lm32(port + 2);
        let pm = self.deref(pm_handle, mask).ok_or(Reject::NoPort)?;
        let base = self.lm32(pm);
        if base != screen.base {
            return Err(Reject::NotThisScreen);
        }
        let words =
            |m: &mut Self, a: u32| -> [i16; 4] { [0u32, 2, 4, 6].map(|o| m.lm16(a + o) as i16) };
        let region = |m: &mut Self, handle: u32| -> Option<Vec<u16>> {
            let r = m.deref(handle, mask)?;
            let size = usize::from(m.lm16(r));
            if !(10..=MAX_REGION_BYTES).contains(&size) {
                return None;
            }
            Some((0..size as u32 / 2).map(|i| m.lm16(r + 2 * i)).collect())
        };
        let vis = {
            let h = self.lm32(port + 24);
            region(self, h)
        };
        let clip = {
            let h = self.lm32(port + 28);
            region(self, h)
        };
        // The pattern: a PixPat of type 0 is an old-style pattern whose 8
        // bytes are what its patData handle (+6) leads to (seen in the guest:
        // pat1Data at +20 kept $AA55... while the port erased in white and
        // painted in black); FillRect is handed the 8 bytes directly.
        let pattern = match (op, pat_ptr) {
            (RectOp::Invert, _) => Some([0; 8]),
            (_, Some(p)) => {
                let p = p & mask;
                Some([0u32, 1, 2, 3, 4, 5, 6, 7].map(|i| self.lm8(p + i)))
            }
            _ => {
                let handle = self.lm32(port + if op == RectOp::Erase { 32 } else { 58 });
                match self.deref(handle, mask) {
                    Some(pp) if self.lm16(pp) == 0 => {
                        let data = self.lm32(pp + 6);
                        self.deref(data, mask)
                            .map(|d| [0u32, 1, 2, 3, 4, 5, 6, 7].map(|i| self.lm8(d + i)))
                    }
                    _ => None,
                }
            }
        };
        let view = PortView {
            port_version,
            recording_or_procs: self.lm32(port + 92)
                | self.lm32(port + 96)
                | self.lm32(port + 100)
                | self.lm32(port + 104),
            pn_vis: self.lm16(port + 66) as i16,
            pn_mode: self.lm16(port + 56),
            base,
            row_bytes: self.lm16(pm + 4) & 0x3FFF,
            pixel_size: self.lm16(pm + 32),
            bounds_top_left: (self.lm16(pm + 6) as i16, self.lm16(pm + 8) as i16),
            port_rect: words(self, port + 16),
            vis,
            clip,
            pattern,
            fg_pixel: self.lm32(port + 80),
            bk_pixel: self.lm32(port + 84),
            // patAlign in the QuickDraw globals: 168 bytes below thePort.
            pat_align: (
                self.lm16(globals.wrapping_sub(168)) as i16,
                self.lm16(globals.wrapping_sub(166)) as i16,
            ),
            rect: words(self, rect_ptr & mask),
            cursor_visible: self.lm8(0x8CC) != 0,
            cursor_rect: words(self, 0x83C),
            invert_is_plain: self.lm8(0x938) & 0x80 != 0,
        };
        Ok(view)
    }

    /// Look up where the two patched QuickDraw traps lead (once a frame).
    /// Nothing is hooked before the Finder runs (the table is still being
    /// built and patched during start-up) or without a video card.
    fn refresh_qd_traps(&mut self) {
        self.qd_trap_mask = 0;
        if !self.accel || self.bus.nubus.video_card().is_none() || !self.finder_running() {
            return;
        }
        let mask = if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        };
        let (Some(scroll), Some(copy)) = (
            self.toolbox_trap(TRAP_SCROLL_RECT),
            self.toolbox_trap(TRAP_COPY_BITS),
        ) else {
            return;
        };
        self.qd_scroll_pc = scroll & mask;
        self.qd_copy_pc = copy & mask;
        self.qd_trap_mask = mask;
    }

    /// The screen of the video card, for the fast paths.
    fn accel_screen(&self) -> Option<ScreenView> {
        self.bus.nubus.video_card().map(|(slot, v)| {
            let (width, height) = v.size();
            ScreenView {
                base: mac_devices::nubus::super_base(slot),
                width,
                height,
                row_bytes: v.stride(),
                bits: v.depth().storage_bits(),
            }
        })
    }

    /// `_ScrollRect(rect, dh, dv, updateRgn)` at the ROM routine's entry.
    fn accel_scroll(&mut self) {
        let Some(screen) = self.accel_screen() else {
            return;
        };
        let sp = self.cpu.a[7];
        let ret = self.lm32(sp);
        let update_rgn = self.lm32(sp + 4);
        let (dv, dh) = (self.lm16(sp + 8) as i16, self.lm16(sp + 10) as i16);
        let rect_ptr = self.lm32(sp + 12);
        let pop = 16;
        let hid = self.accel_hid_cursor.take() == Some(sp);
        let view = match self.port_view(RectOp::Erase, &screen, rect_ptr, None) {
            Ok(v) => v,
            Err(why) => return self.accel_declined(why, hid, pop, ret),
        };
        let plan = match scroll_plan(&view, &screen, dh, dv) {
            Ok(plan) => plan,
            Err(why) => return self.accel_declined(why, hid, pop, ret),
        };
        // The update region becomes the strip (a rectangular region: size 10
        // and the bounding box).
        let mask = if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        };
        let Some(rgn) = self.deref(update_rgn, mask) else {
            return self.accel_declined(Reject::Region, hid, pop, ret);
        };
        if let Some(card) = self.bus.nubus.video_card_mut() {
            let mut surface = card.surface();
            surface.copy(plan.from, plan.to);
            let (pat, fg, bk, origin) = plan.pattern;
            surface.pattern(plan.vacated, pat, fg, bk, origin);
        }
        self.sm16(rgn, 10);
        for (i, v) in plan.update.iter().enumerate() {
            self.sm16(rgn + 2 + 2 * i as u32, *v as u16);
        }
        self.accel_stats.scrolls += 1;
        self.accel_stats.pixels += (plan.to.w * plan.to.h + plan.vacated.w * plan.vacated.h) as u64;
        self.accel_return(hid, pop, ret);
    }

    /// A `_CopyBits` bit map argument: an old bit map, a pixel map, or a
    /// colour port's `portBits` (whose `baseAddr` is the pixel map handle and
    /// whose `rowBytes` has both top bits set).
    fn bits_view(&mut self, ptr: u32, mask: u32) -> Option<BitsView> {
        let p = ptr & mask;
        if p == 0 {
            return None;
        }
        let row = self.lm16(p + 4);
        let pm = match row & 0xC000 {
            0xC000 => {
                let handle = self.lm32(p);
                self.deref(handle, mask)?
            }
            0x8000 => p,
            _ => {
                return Some(BitsView {
                    base: self.lm32(p),
                    row_bytes: row & 0x3FFF,
                    pixel_size: 1,
                    bounds_top_left: (self.lm16(p + 6) as i16, self.lm16(p + 8) as i16),
                    table: 0,
                })
            }
        };
        Some(BitsView {
            base: self.lm32(pm),
            row_bytes: self.lm16(pm + 4) & 0x3FFF,
            pixel_size: self.lm16(pm + 32),
            bounds_top_left: (self.lm16(pm + 6) as i16, self.lm16(pm + 8) as i16),
            table: self.lm32(pm + 42) & mask,
        })
    }

    /// `_CopyBits(srcBits, dstBits, srcRect, dstRect, mode, maskRgn)` at the
    /// ROM routine's entry.
    fn accel_copy(&mut self) {
        let Some(screen) = self.accel_screen() else {
            return;
        };
        let mask = if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        };
        let sp = self.cpu.a[7];
        let ret = self.lm32(sp);
        let mask_rgn = self.lm32(sp + 4) & mask;
        let mode = self.lm16(sp + 8);
        let (dst_rect_ptr, src_rect_ptr) = (self.lm32(sp + 10), self.lm32(sp + 14));
        let (dst_bits, src_bits) = (self.lm32(sp + 18), self.lm32(sp + 22));
        let pop = 26;
        let hid = self.accel_hid_cursor.take() == Some(sp);
        // The cheap test first: both bit maps on this screen.
        let (Some(src), Some(dst)) = (
            self.bits_view(src_bits, mask),
            self.bits_view(dst_bits, mask),
        ) else {
            return self.accel_declined(Reject::NotScreenToScreen, hid, pop, ret);
        };
        if src.base != screen.base || dst.base != screen.base {
            return self.accel_declined(Reject::NotScreenToScreen, hid, pop, ret);
        }
        let view = match self.port_view(RectOp::Invert, &screen, dst_rect_ptr, None) {
            Ok(v) => v,
            Err(why) => return self.accel_declined(why, hid, pop, ret),
        };
        let src_rect = [0u32, 2, 4, 6].map(|o| self.lm16((src_rect_ptr & mask) + o) as i16);
        let plan = match copy_plan(
            &view, &screen, &src, &dst, src_rect, view.rect, mode, mask_rgn,
        ) {
            Ok(plan) => plan,
            Err(why) => return self.accel_declined(why, hid, pop, ret),
        };
        if let Some(card) = self.bus.nubus.video_card_mut() {
            card.surface().copy_many(plan.delta, &plan.pieces);
        }
        self.accel_stats.copies += 1;
        self.accel_stats.pixels += plan.pieces.iter().map(|r| (r.w * r.h) as u64).sum::<u64>();
        self.accel_return(hid, pop, ret);
    }

    /// The pointer a handle leads to (`None` for a nil handle or pointer).
    fn deref(&mut self, handle: u32, mask: u32) -> Option<u32> {
        let h = handle & mask;
        if h == 0 {
            return None;
        }
        let p = self.lm32(h) & mask;
        (p != 0).then_some(p)
    }

    /// Run QuickDraw calls in the guest, in the Window Manager's colour port
    /// (the whole screen, global coordinates), at the program's next event
    /// call: `_GetPort`, `_SetPort(WMgrCPort)`, `_ClipRect(clip)`, the words
    /// `body` builds, and `_SetPort` back. `body` gets the address of a
    /// 64-byte data area (its first bytes are filled from `data`) and returns
    /// the 68k words of the calls. Returns the instructions taken and the
    /// data area afterwards; `None` when no event call came within `max`
    /// instructions or the calls did not return.
    fn guest_qd(
        &mut self,
        clip: [i16; 4],
        data: &[u8],
        body: impl FnOnce(u32) -> Vec<u16>,
        max: u32,
    ) -> Option<(u64, Vec<u8>)> {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        if !self.step_to_event_call(max) {
            return None;
        }
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(512);
        let (save_at, clip_at, data_at, code) = (base + 8, base + 16, base + 32, base + 112);
        self.sm32(base, SENTINEL);
        self.sm32(save_at, 0);
        for (i, v) in clip.iter().enumerate() {
            self.sm16(clip_at + 2 * i as u32, *v as u16);
        }
        for i in 0..64u32 {
            let b = data.get(i as usize).copied().unwrap_or(0);
            self.sm8(data_at + i, b);
        }
        let mut words: Vec<u16> = Vec::new();
        let push_long = |w: &mut Vec<u16>, v: u32| {
            w.extend([0x2F3C, (v >> 16) as u16, v as u16]); // move.l #v,-(a7)
        };
        push_long(&mut words, save_at);
        words.push(0xA874); // _GetPort
        words.extend([0x2F38, 0x0D2C, 0xA873]); // move.l WMgrCPort,-(a7) ; _SetPort
        push_long(&mut words, clip_at);
        words.push(0xA87B); // _ClipRect
        words.extend(body(data_at));
        words.extend([0x2F39, (save_at >> 16) as u16, save_at as u16, 0xA873]); // _SetPort(saved)
        words.push(0x4E75);
        assert!(words.len() <= 190, "the stub has room for 190 words");
        for (i, w) in words.iter().enumerate() {
            self.sm16(code + 2 * i as u32, *w);
        }
        self.cpu.a[7] = base;
        self.cpu.pc = code;
        let mut n = 0u64;
        while self.cpu.pc != SENTINEL && n < 400_000_000 {
            self.step();
            n += 1;
        }
        let done = self.cpu.pc == SENTINEL;
        let out: Vec<u8> = (0..64).map(|i| self.lm8(data_at + i)).collect();
        (self.cpu.d, self.cpu.a, self.cpu.pc) = (saved.0, saved.1, saved.2);
        self.cpu.set_sr(saved.3);
        done.then_some((n, out))
    }

    /// Make the guest draw a rectangle with its own QuickDraw in the Window
    /// Manager's port (clipped to `rect`): `_PaintRect`, `_EraseRect`,
    /// `_InvertRect` or `_FillRect(rect, pattern)`. `rect` is (top, left,
    /// bottom, right). Returns the number of instructions the calls took.
    /// For tests and benchmarks of the drawing paths.
    pub fn guest_rect_call(
        &mut self,
        op: RectOp,
        rect: [i16; 4],
        pattern: [u8; 8],
        max: u32,
    ) -> Option<u64> {
        let mut data = Vec::new();
        for v in rect {
            data.extend(v.to_be_bytes());
        }
        data.extend(pattern);
        let body = |at: u32| {
            let mut w = vec![0x2F3C, (at >> 16) as u16, at as u16]; // rect
            match op {
                RectOp::Paint => w.push(0xA8A2),
                RectOp::Erase => w.push(0xA8A3),
                RectOp::Invert => w.push(0xA8A4),
                RectOp::Fill => {
                    let pat = at + 8;
                    w.extend([0x2F3C, (pat >> 16) as u16, pat as u16, 0xA8A5]);
                }
            }
            w
        };
        self.guest_qd(rect, &data, body, max).map(|r| r.0)
    }

    /// Make the guest scroll `rect` by (`dh`, `dv`) with its own
    /// `_ScrollRect` in the Window Manager's port (clipped to `clip`), with a
    /// fresh region for the update region. Returns the instructions taken and
    /// the first 16 words of the update region afterwards.
    pub fn guest_scroll_call(
        &mut self,
        rect: [i16; 4],
        clip: [i16; 4],
        dh: i16,
        dv: i16,
        max: u32,
    ) -> Option<(u64, Vec<u16>)> {
        let mut data = Vec::new();
        for v in rect {
            data.extend(v.to_be_bytes());
        }
        let body = |at: u32| {
            let (rgn_at, buf) = (at + 8, at + 16);
            let long = |v: u32| [(v >> 16) as u16, v as u16];
            let mut w = vec![0x598F, 0xA8D8]; // subq.l #4,a7 ; _NewRgn
            w.push(0x23DF); // move.l (a7)+,rgn_at
            w.extend(long(rgn_at));
            w.push(0x2F3C); // rect
            w.extend(long(at));
            w.extend([0x3F3C, dh as u16, 0x3F3C, dv as u16]);
            w.push(0x2F39); // move.l rgn_at,-(a7)
            w.extend(long(rgn_at));
            w.push(0xA8EF); // _ScrollRect
                            // Copy 32 bytes of the region out: movea.l rgn_at,a0 ;
                            // movea.l (a0),a0 ; lea buf,a1 ; moveq #32,d0 ; _BlockMove
            w.push(0x2079);
            w.extend(long(rgn_at));
            w.push(0x2050);
            w.push(0x43F9);
            w.extend(long(buf));
            w.extend([0x7020, 0xA02E]);
            w.push(0x2F39); // _DisposeRgn(rgn)
            w.extend(long(rgn_at));
            w.push(0xA8D9);
            w
        };
        let (n, out) = self.guest_qd(clip, &data, body, max)?;
        let region = out[16..48]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b))
            .collect();
        Some((n, region))
    }

    /// Make the guest copy `src` to `dst` on the screen with its own
    /// `_CopyBits` (the Window Manager port's bits as source and
    /// destination, `srcCopy`, no mask region), clipped to `clip`. Returns
    /// the instructions taken.
    pub fn guest_copy_call(
        &mut self,
        src: [i16; 4],
        dst: [i16; 4],
        clip: [i16; 4],
        max: u32,
    ) -> Option<u64> {
        let mut data = Vec::new();
        for v in src.into_iter().chain(dst) {
            data.extend(v.to_be_bytes());
        }
        let body = |at: u32| {
            let long = |v: u32| [(v >> 16) as u16, v as u16];
            // movea.l WMgrCPort,a0 ; pea 2(a0) twice: portBits as srcBits, dstBits
            let mut w = vec![0x2078, 0x0D2C, 0x4868, 0x0002, 0x4868, 0x0002];
            w.push(0x2F3C);
            w.extend(long(at)); // srcRect
            w.push(0x2F3C);
            w.extend(long(at + 8)); // dstRect
            w.extend([0x3F3C, 0x0000, 0x42A7, 0xA8EC]); // srcCopy ; nil ; _CopyBits
            w
        };
        self.guest_qd(clip, &data, body, max).map(|r| r.0)
    }

    /// The front window's title and where its content begins on the screen
    /// (x, y), from the Window Manager's list (`WindowList`, $9D6) and the
    /// window's content region (`contRgn`, global coordinates). `None`
    /// without a window.
    pub fn front_window(&mut self) -> Option<(String, i16, i16)> {
        let mask = if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        };
        let w = self.lm32(0x9D6) & mask;
        if w == 0 {
            return None;
        }
        let region = self.lm32(w + 118) & mask;
        let bbox = (self.lm32(region) & mask) + 2;
        let (top, left) = (self.lm16(bbox) as i16, self.lm16(bbox + 2) as i16);
        let title = self.lm32(w + 134) & mask;
        let text = self.lm32(title) & mask;
        let name = (1..=u32::from(self.lm8(text)))
            .map(|i| self.lm8(text + i) as char)
            .collect();
        Some((name, left, top))
    }

    /// The main screen as QuickDraw has it: (driver reference number,
    /// `baseAddr`, `rowBytes` without its flag bits, `pixelSize`), from
    /// `MainDevice` ($8A4) and its pixel map.
    pub fn main_screen(&mut self) -> (i16, u32, u16, u16) {
        let mask = self.address_mask();
        let h = self.lm32(0x8A4) & mask;
        self.screen_at(h)
    }

    /// Every screen QuickDraw has, in the order of its device list
    /// (`DeviceList`, $8A8, each `GDevice`'s `gdNextGD`): for each what
    /// [`Self::main_screen`] gives, and its place on the desktop
    /// (`gdRect`: top, left, bottom, right).
    pub fn screens(&mut self) -> Vec<(ScreenInfo, [i16; 4])> {
        let mask = self.address_mask();
        let mut out = Vec::new();
        let mut h = self.lm32(0x8A8) & mask;
        while h != 0 && out.len() < 8 {
            let gd = self.lm32(h) & mask;
            let rect = [0, 2, 4, 6].map(|i| self.lm16(gd + 34 + i) as i16);
            out.push((self.screen_at(h), rect));
            h = self.lm32(gd + 30) & mask;
        }
        out
    }

    /// The bits of an address the Memory Manager uses in the running mode.
    fn address_mask(&mut self) -> u32 {
        if self.addressing_32bit() {
            u32::MAX
        } else {
            0x00FF_FFFF
        }
    }

    /// The screen of the `GDHandle` `h`, as [`Self::main_screen`] gives it.
    fn screen_at(&mut self, h: u32) -> (i16, u32, u16, u16) {
        let mask = self.address_mask();
        let gd = self.lm32(h) & mask;
        let pmh = self.lm32(gd + 22) & mask;
        let pm = self.lm32(pmh) & mask;
        (
            self.lm16(gd) as i16,
            self.lm32(pm),
            self.lm16(pm + 4) & 0x3FFF,
            self.lm16(pm + 32),
        )
    }

    /// Whether the Mac OS runs with 32-bit addressing (low-memory `MMU32Bit`,
    /// `$CB2`): the start-up code sets it from the Memory control panel's
    /// flag in parameter RAM byte [`PRAM_MM_FLAGS`].
    pub fn addressing_32bit(&mut self) -> bool {
        self.lm8(0xCB2) != 0
    }

    /// A CD-ROM drive is write protected: set the drive queue element's
    /// write-protect flag (byte -4; the generic SCSI disk driver never reports
    /// it) so the File Manager mounts the volume locked and refuses writes
    /// itself instead of sending WRITE commands the target must reject. The
    /// driver reference number of SCSI ID n is -33 - n.
    fn protect_cd_drive(&mut self, drive: u16) {
        let Some(e) = self.drive_queue_element(drive) else {
            return;
        };
        let refnum = self.lm16(e.wrapping_add(8)) as i16;
        let id = -33 - i32::from(refnum);
        if (0..7).contains(&id) && self.bus.scsi.is_cdrom(id as u8) {
            self.sm8(e.wrapping_sub(4), 0x80);
        }
    }

    /// Post a disk-inserted event for `drive` (`_PostEvent`, event 7, message
    /// $FFFF0000 + drive) exactly as the floppy driver does: the Event Manager
    /// mounts the volume in the application's own context when the event is
    /// fetched and the Finder gets its icon (a `_MountVol` run from outside
    /// mounts the volume without telling the Finder).
    fn post_disk_event(&mut self, drive: u16) -> i32 {
        self.run_trap_stub(0xA02F, 7, 0xFFFF_0000 | u32::from(drive), 0, false)
    }

    /// `_MountVol` for every SCSI drive the boot did not mount; returns the
    /// (drive, result) pairs.
    pub fn mount_scsi_volumes(&mut self) -> Vec<(u16, i32)> {
        let mut out = Vec::new();
        for drive in self.unmounted_fixed_drives() {
            let r = self.run_trap(0xA00F, drive);
            out.push((drive, r));
        }
        out
    }

    /// (state, wait, passes) of the delayed mount (diagnostics).
    pub fn scsi_mount_state(&self) -> (u8, u32, u32) {
        (
            self.scsi_mount,
            self.scsi_mount_wait,
            self.scsi_mount_passes,
        )
    }

    /// The Finder is the running application (low memory CurApName, $910).
    pub fn finder_running(&mut self) -> bool {
        const NAME: &[u8; 6] = b"Finder";
        (0..6).all(|i| self.bus.ram.get(0x911 + i).copied() == Some(NAME[i]))
            && self.bus.ram.get(0x910).copied() == Some(6)
    }

    /// Put a card in NuBus slot `slot` ("D" or "E"): "anubus-gfx" is the
    /// Anubus Virtual Display's NuBus card ("color-video", its older name,
    /// is taken too) with `vram_kb` of video RAM (the 68k Slot
    /// Manager driver of `mac_devices::vcv_driver`). It becomes the main
    /// display; the on-board DAFB then senses no monitor.
    pub fn install_card(&mut self, slot: &str, card: &str, vram_kb: usize) -> bool {
        self.install_card_sized(slot, card, vram_kb, None)
    }

    /// [`Self::install_card`] with a fixed screen size for a video card (a
    /// monitor of `size` pixels: the card starts there and lists only that
    /// size's depths); `None` is the multi-resolution card that starts at
    /// 640x480.
    pub fn install_card_sized(
        &mut self,
        slot: &str,
        card: &str,
        vram_kb: usize,
        size: Option<(u32, u32)>,
    ) -> bool {
        let Some(n) = slot
            .chars()
            .next()
            .and_then(|c| c.to_digit(16))
            .filter(|n| (self.bus.first_slot()..=0xE).contains(n) && slot.len() == 1)
        else {
            return false;
        };
        match card {
            c if mac_devices::nubus::is_video_card(c) => {
                let video = match size {
                    Some((w, h)) => {
                        match mac_devices::nubus::VideoCard::with_resolution(vram_kb, w, h) {
                            Some(v) => v,
                            None => return false,
                        }
                    }
                    None => mac_devices::nubus::VideoCard::new(vram_kb),
                };
                let ok = self.bus.nubus.install(n as u8, Box::new(video));
                if ok {
                    // The card becomes the main display: the DAFB senses no monitor.
                    self.card_is_main = true;
                    self.bus.dafb.monitor_code = mac_devices::dafb::SENSE_NONE;
                }
                ok
            }
            _ => false,
        }
    }

    /// Screen size in pixels.
    pub fn screen_size(&self) -> (u32, u32) {
        match self.bus.nubus.color_frame() {
            Some(f) if self.card_is_main => (f.width, f.height),
            _ => (640, 480),
        }
    }

    /// The ROM boots on its own; nothing to pace.
    pub fn boot_pacing_done(&self) -> bool {
        true
    }

    // ---- floppy drives: HLE of the `.Sony` driver ---------------------------

    /// Re-read the driver globals' current drive number (word at +18 of the
    /// block low-memory pointer $134 points to) for the IWM glue.
    fn refresh_sony_drive(&mut self) {
        let g = self.lm32(0x134);
        self.bus.sony_drive = if g < 0x1000 || g == 0xFFFF_FFFF {
            0
        } else {
            self.lm16(g.wrapping_add(18))
        };
    }

    /// A guest buffer address: 32-bit as is when the page tables know it,
    /// else with the flag byte of a 24-bit-mode address stripped.
    fn buf_addr(&mut self, a: u32) -> u32 {
        if !self.cpu.mmu.active || a >> 24 == 0 {
            return a;
        }
        let (sr, _) = self.cpu.mmu.test(&mut self.bus, a, 5, false);
        if sr & 1 != 0 {
            a
        } else {
            a & 0xFF_FFFF
        }
    }

    /// The drive queue ($30A): (drive number, disk-in-place byte, size in blocks).
    pub fn drive_queue(&mut self) -> Vec<(u16, u8, u32, i16, [u8; 4])> {
        let mut out = Vec::new();
        let mut e = self.lm32(0x30A);
        for _ in 0..32 {
            if e == 0 || e >= 0x8000_0000 {
                break;
            }
            let size = self.lm32(e.wrapping_add(12));
            let flags = [
                self.lm8(e.wrapping_sub(4)),
                self.lm8(e.wrapping_sub(3)),
                self.lm8(e.wrapping_sub(2)),
                self.lm8(e.wrapping_sub(1)),
            ];
            out.push((
                self.lm16(e.wrapping_add(6)),
                self.lm8(e.wrapping_sub(3)),
                size,
                self.lm16(e.wrapping_add(8)) as i16,
                flags,
            ));
            e = self.lm32(e);
        }
        out
    }

    /// Complete a PRAM read or write at once. The ROM asks the Egret Manager (trap
    /// $A092) for PRAM bytes while interrupts are still masked, and the manager
    /// only queues the request: the data would arrive after the Memory Manager
    /// has already read the byte ($1EFC = PRAM $8A) it chooses its zone layout
    /// from. The request block (A0): type, command (2 read, 8 write), address
    /// word (+$100), length word at +6, buffer pointer at +8.
    fn serve_egret_pram(&mut self) {
        let block = self.cpu.a[0];
        let cmd = self.lm8(block.wrapping_add(1));
        let addr = usize::from(self.lm16(block.wrapping_add(2)) & 0xFF);
        let len = usize::from(self.lm16(block.wrapping_add(6)));
        let buf = self.lm32(block.wrapping_add(8));
        if self.lm8(block) != 1 || !matches!(cmd, 2 | 8) {
            return;
        }
        for i in 0..len {
            if cmd == 2 {
                let v = self.bus.rtc.pram.get(addr + i).copied().unwrap_or(0xFF);
                self.sm8(buf.wrapping_add(i as u32), v);
            } else {
                let v = self.lm8(buf.wrapping_add(i as u32));
                if let Some(slot) = self.bus.rtc.pram.get_mut(addr + i) {
                    *slot = v;
                }
            }
        }
        // Skip the trap: D0 = 0 is what the caller sets next.
        self.cpu.pc = EGRET_PRAM_TRAP + 2;
    }

    /// A long word of physical RAM (diagnostics and tests).
    pub fn peek_phys32(&self, a: u32) -> u32 {
        let i = a as usize;
        self.bus
            .ram
            .get(i..i + 4)
            .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// `_UnmountVol` then `_Eject`, like dragging the disk to the Trash.
    fn run_eject(&mut self, drive: u16) {
        for trap in [0xA00Eu16, 0xA017] {
            self.run_trap(trap, drive);
        }
        if self.finish_cd_eject(drive) {
            return;
        }
        self.remove_media(drive);
    }

    /// A blank disk drive queue element has size 0; give it the image size.
    fn fill_missing_drive_sizes(&mut self) {
        for (drive, len) in [
            (INT_DRIVE, self.bus.floppy.as_ref().map(Vec::len)),
            (EXT_DRIVE, self.bus.floppy2.as_ref().map(Vec::len)),
        ] {
            let Some(len) = len else { continue };
            if let Some(q) = self.drive_queue_element(drive) {
                if self.lm16(q.wrapping_add(12)) == 0 && self.lm16(q.wrapping_add(14)) == 0 {
                    let blocks = (len / 512) as u32;
                    self.sm16(q.wrapping_add(12), blocks as u16);
                    self.sm16(q.wrapping_add(14), (blocks >> 16) as u16);
                }
            }
        }
    }

    /// Once per frame: swaps, forced ejects, a queued second disk.
    fn floppy_housekeeping(&mut self) {
        if let Some((slot, image, wait)) = self.pending_swap.take() {
            if self.floppy_data(slot).is_some() {
                self.pending_swap = Some((slot, image, wait));
            } else if wait > 0 {
                self.pending_swap = Some((slot, image, wait - 1));
            } else {
                self.insert_floppy_now(slot, image);
            }
        }
        if let Some(drive) = self.pending_eject {
            self.eject_wait += 1;
            if self.eject_wait > EJECT_PATIENCE {
                self.pending_eject = None;
                self.remove_media(drive);
            }
        }
        if self.pending_floppy1.is_some() && self.frames.is_multiple_of(30) && self.finder_running()
        {
            if let Some(image) = self.pending_floppy1.take() {
                self.mount_floppy(image, false);
            }
        }
        if self.pending_floppy2.is_some() && self.frames.is_multiple_of(30) && self.finder_running()
        {
            if let Some(image) = self.pending_floppy2.take() {
                self.mount_floppy2(image);
            }
        }
        if self.frames.is_multiple_of(15) {
            self.fill_missing_drive_sizes();
        }
    }

    /// Mount a disk image (raw or Disk Copy 4.2) in the internal drive.
    pub fn mount_floppy(&mut self, image: Vec<u8>, _force: bool) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.bus
            .iwm
            .set_disk(true, disk.data.len() >= 800 * 1024, false);
        // A disk put in by hand replaces one waiting for the Finder.
        self.pending_floppy1 = None;
        self.bus.floppy = Some(disk.data);
        true
    }

    /// Mount a disk image in the external drive.
    pub fn mount_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.bus
            .iwm
            .set_ext_disk(disk.data.len() >= 800 * 1024, false);
        self.bus.floppy2 = Some(disk.data);
        true
    }

    /// Hold a disk for the external drive until the Finder runs, then insert it.
    pub fn queue_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.pending_floppy2 = Some(image);
        true
    }

    /// Hold a disk for floppy drive `slot` (1 = internal, 2 = external) until
    /// the Finder runs, then insert it. A disk in the internal drive at
    /// power-on that is not a startup disk is ejected by the ROM, as on a
    /// real Mac; the desktop holds such a disk back while a hard disk starts
    /// the machine. Returns false if the drive cannot read the image.
    /// A disk is waiting for the Finder to go into drive `slot`
    /// (see [`Self::queue_floppy`]).
    pub fn floppy_held(&self, slot: u8) -> bool {
        if slot == 1 {
            self.pending_floppy1.is_some()
        } else {
            self.pending_floppy2.is_some()
        }
    }

    /// A swap into drive `slot` is under way (the old disk is out, the new
    /// one not yet in).
    pub fn floppy_swapping(&self, slot: u8) -> bool {
        self.pending_swap.as_ref().is_some_and(|s| s.0 == slot)
    }

    /// Forget a disk waiting for drive `slot`.
    pub fn drop_held_floppy(&mut self, slot: u8) {
        if slot == 1 {
            self.pending_floppy1 = None;
        } else {
            self.pending_floppy2 = None;
        }
    }

    pub fn queue_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        if slot != 1 {
            return self.queue_floppy2(image);
        }
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        self.pending_floppy1 = Some(image);
        true
    }

    pub fn insert_floppy_now(&mut self, slot: u8, image: Vec<u8>) -> bool {
        if slot == 1 {
            self.mount_floppy(image, false)
        } else {
            self.mount_floppy2(image)
        }
    }

    /// Ask the Mac OS to eject the disk in `slot` at its next event call.
    pub fn eject_floppy(&mut self, slot: u8) -> u16 {
        let drive = if slot == 1 { INT_DRIVE } else { EXT_DRIVE };
        self.pending_eject = Some(drive);
        self.eject_wait = 0;
        drive
    }

    /// The final contents of the disk that last left `slot`, once.
    pub fn take_ejected(&mut self, slot: u8) -> Option<Vec<u8>> {
        self.ejected[usize::from(slot != 1)].take()
    }

    /// Take the disk out now, whatever the guest is doing.
    pub fn force_eject(&mut self, slot: u8) {
        let drive = if slot == 1 { INT_DRIVE } else { EXT_DRIVE };
        if self.pending_eject == Some(drive) {
            self.pending_eject = None;
        }
        self.remove_media(drive);
    }

    /// Replace the disk in `slot`: eject, then insert the new one a moment
    /// later so the driver sees the drive empty.
    pub fn swap_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > MAX_FLOPPY {
            return false;
        }
        if self.floppy_data(slot).is_some() {
            self.eject_floppy(slot);
            self.pending_swap = Some((slot, image, SWAP_GAP));
            true
        } else {
            self.insert_floppy_now(slot, image)
        }
    }

    /// The disk in floppy drive `slot` (1 = internal, 2 = external), if any.
    pub fn floppy_data(&self, slot: u8) -> Option<&[u8]> {
        match slot {
            1 => self.bus.floppy.as_deref(),
            _ => self.bus.floppy2.as_deref(),
        }
    }

    /// The Quadra 900's IOPs, after an instruction: the messages the host
    /// sent or answered since the last look. The SWIM IOP's firmware serves
    /// ADB and the floppy drives; the SCC IOP's (serial ports, not modelled)
    /// completes every message unchanged.
    fn serve_iops(&mut self) {
        if self.bus.iop_swim.take_kick() {
            let mut iop = std::mem::take(&mut self.bus.iop_swim);
            let mut fw = std::mem::take(&mut self.bus.swim_fw);
            let mut adb = std::mem::replace(&mut self.bus.adb, AdbTransceiver::new());
            let (mut f1, mut f2) = (self.bus.floppy.take(), self.bus.floppy2.take());
            let [mut e1, mut e2] = std::mem::take(&mut self.ejected);
            let io = fw.service(
                &mut iop,
                &mut adb,
                [&mut f1, &mut f2],
                [&mut e1, &mut e2],
                &mut GuestMemory(self),
            );
            self.bus.iop_swim = iop;
            self.bus.swim_fw = fw;
            self.bus.adb = adb;
            (self.bus.floppy, self.bus.floppy2) = (f1, f2);
            self.ejected = [e1, e2];
            for (d, n) in io.sectors.iter().enumerate() {
                self.fd_io[d][0] += n[0];
                self.fd_io[d][1] += n[1];
            }
            self.bus.sync_iop_irq();
        }
        if self.bus.iop_scc.take_kick() {
            for (chan, msg) in self.bus.iop_scc.take_sends() {
                self.bus.iop_scc.complete_send(chan, &msg);
            }
            self.bus.iop_scc.take_replies();
        }
    }

    /// The SWIM IOP firmware's own loop, once a frame: ADB autopolling and
    /// disks going in.
    fn tick_iops(&mut self) {
        let b = &mut self.bus;
        b.swim_fw
            .tick(&mut b.iop_swim, &mut b.adb, [&b.floppy, &b.floppy2]);
        b.sync_iop_irq();
    }

    /// The ROM's tick source: VIA1 CA1 once per frame.
    /// Frames the Sonic sent go to the host's network; frames from it are
    /// received into the Mac's buffers.
    fn pump_ethernet(&mut self) {
        let sent = self.bus.wombat.sonic.take_sent();
        let Some(nat) = self.nat.as_mut() else {
            return;
        };
        for f in &sent {
            nat.send(f);
        }
        for f in nat.poll() {
            let ram = &mut self.bus.ram[..];
            self.bus.wombat.sonic.receive(&f, ram);
        }
        self.bus.sync_slot_irq();
    }

    fn vblank(&mut self) {
        if self.bus.q900 {
            self.tick_iops();
        }
        self.refresh_sony_drive();
        self.floppy_housekeeping();
        // The vertical blank is DAFB's interrupt (slot $F); the OS's slot
        // interrupt handler turns it into the 60 Hz tick on VIA1 CA1.
        self.refresh_qd_traps();
        // The Wombat board makes the 60.15 Hz tick on VIA1 CA1 itself.
        if self.bus.is_wombat() {
            self.bus.via.raise(IRQ_CA1);
            self.pump_ethernet();
        }
        self.bus.dafb.vblank();
        self.bus.nubus.vblank();
        self.bus.sync_slot_irq();
        self.frames += 1;
    }
}

impl Guest68k for Quadra700 {
    /// Through the 68040 MMU, as the OS sees memory.
    fn g8(&mut self, a: u32) -> u8 {
        self.lm8(a)
    }

    fn p8(&mut self, a: u32, v: u8) {
        self.sm8(a, v);
    }

    /// 32-bit pointers (the OS may run with 32-bit addressing); the queues
    /// are in the system heap, far below the ROM and I/O.
    fn link(&self, p: u32) -> Option<u32> {
        (p != 0 && p < 0x4000_0000).then_some(p)
    }

    fn scsi(&self) -> &Ncr5380 {
        &self.bus.scsi
    }

    fn scsi_mut(&mut self) -> &mut Ncr5380 {
        &mut self.bus.scsi
    }

    fn floppy_drives(&self) -> (u16, u16) {
        (INT_DRIVE, EXT_DRIVE)
    }

    fn floppy_bay(&mut self) -> FloppyBay<'_> {
        FloppyBay {
            internal: &mut self.bus.floppy,
            external: &mut self.bus.floppy2,
            ejected: &mut self.ejected,
            iwm: &mut self.bus.iwm,
            swim: None,
        }
    }

    fn request_eject(&mut self, drive: u16) {
        self.pending_eject = Some(drive);
        self.eject_wait = 0;
    }

    fn sony_block(&self) -> u32 {
        self.cpu.a[0]
    }

    fn sony_moved(&mut self, ext: bool, write: bool, blocks: u32) {
        self.fd_io[usize::from(ext)][usize::from(write)] += u64::from(blocks);
    }

    /// The driver's own completion code, in the half of the address space
    /// the driver was called in: with 32-bit addressing the ROM runs at
    /// $408x_xxxx and $0086_xxxx is RAM, not the 24-bit alias of the ROM.
    fn sony_finish(&mut self, d0: u32) {
        self.cpu.d[0] = d0;
        let sr = self.cpu.sr() & 0xF8FF;
        self.cpu.set_sr(sr);
        self.cpu.pc = (self.cpu.pc & 0xFF00_0000) | SONY_EPILOGUE;
    }

    /// A buffer address that is unmapped as it stands is taken in its
    /// 24-bit form (the OS may leave flag bits in the top byte).
    fn sony_buffer(&mut self, raw: u32) -> u32 {
        self.buf_addr(raw)
    }
}

impl Machine for Quadra700 {
    fn step_frame(&mut self) {
        self.frame_done = false;
        while !self.frame_done {
            self.step();
        }
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        FrameBuffer {
            width: 640,
            height: 480,
            stride: 80,
            format: PixelFormat::Mono1,
            data: &self.bus.dafb.vram[..80 * 480],
        }
    }

    fn color_frame(&self) -> Option<ColorFrame<'_>> {
        if self.card_is_main {
            if let Some(f) = self.bus.nubus.color_frame() {
                return Some(f);
            }
        }
        self.bus.dafb.color_frame(640, 480)
    }

    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio);
    }

    fn audio_sample_rate(&self) -> u32 {
        22_254
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.bus.adb.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.bus.adb.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.bus.adb.mouse_button(down);
    }

    fn insert_floppy(&mut self, drive: usize, image: Vec<u8>) {
        self.insert_floppy_now(if drive == 0 { 1 } else { 2 }, image);
    }

    fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
        self.frame_pos = 0;
        self.dev_accum = 0;
        self.second_accum = 0;
    }
}

/// Guest memory for the SWIM IOP's floppy transfers: a buffer address as the
/// driver passed it, through the page tables.
struct GuestMemory<'a>(&'a mut Quadra700);

impl mac_devices::iop::HostMemory for GuestMemory<'_> {
    fn read8(&mut self, a: u32) -> u8 {
        let a = self.0.buf_addr(a);
        self.0.lm8(a)
    }

    fn write8(&mut self, a: u32, v: u8) {
        let a = self.0.buf_addr(a);
        self.0.sm8(a, v);
    }
}
