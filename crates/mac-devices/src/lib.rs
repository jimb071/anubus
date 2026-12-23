//! Reusable peripherals shared between Mac models.
//!
//! The VIA and RTC are functional; the SCC, SCSI and IWM are minimal
//! "idle device" models that let the boot ROM's probes complete. They are
//! filled in as later phases need them.

pub mod adb;
pub mod anubus_gfx;
pub mod anubus_ndrv;
pub mod anubus_rom;
pub mod asc;
pub mod ata;
pub mod blit;
pub mod bytes;
pub mod cd_audio;
pub mod cmd646;
pub mod console;
pub mod cuda;
pub mod dafb;
pub mod dbdma;
pub mod ddc;
pub mod direct_input;
pub mod egret;
pub mod floppy;
#[cfg(feature = "gpu")]
pub mod gpu_host;
pub mod hid;
pub mod imagewriter;
pub mod iop;
pub mod laserwriter;
pub mod localtalk;
pub mod mesh;
pub mod ncr53c96;
pub mod nubus;
pub mod ohci;
pub mod pci;
pub mod pci_bridge;
pub mod r128_3d;
pub mod r128_engine;
pub mod radeon_3d;
pub mod radeon_cp;
#[cfg(feature = "gpu")]
mod radeon_gpu;
pub mod radeon_raster;
pub mod radeon_rom;
pub mod rage128;
pub mod rage128_pci;
pub mod rtc;
pub mod scc;
pub mod screamer;
pub mod scsi;
pub mod sense;
pub mod slirp;
pub mod sonic;
pub mod swim;
pub mod sym53c875;
pub mod usb_card;
pub mod valkyrie;
pub mod vcv_driver;
pub mod via6522;
pub mod voodoo2;
pub mod vsa100;

pub use adb::AdbTransceiver;
pub use rtc::Rtc;
pub use scc::Scc;
pub use scsi::{HostXfer, Ncr5380};
pub use swim::Swim;
pub use via6522::Via6522;

/// IWM floppy controller with one Sony 3.5" drive and no disk inserted.
///
/// Tracks the sixteen soft-switch lines; status reads return the drive's
/// sense line selected by (CA2, CA1, CA0, SEL) where SEL is the VIA head-select
/// line (PA5), supplied by the machine through [`Iwm::sel`].
/// Media state of the external floppy drive.
#[derive(Debug, Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct ExtDrive {
    pub disk_present: bool,
    pub double_sided: bool,
    pub write_protected: bool,
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Iwm {
    /// ph0-ph3, motor, drive select, q6, q7.
    lines: u8,
    mode: u8,
    /// Head-select line (VIA PA5).
    pub sel: bool,
    /// VIA PA4: the internal drive is selected (the only drive present).
    pub internal_selected: bool,
    /// An external floppy drive is connected (the selected drive when
    /// `internal_selected` is false).
    pub ext_present: bool,
    /// Drive numbers the `.Sony` driver gives the internal and external
    /// drive (the driver's current drive, read from its globals by the bus).
    pub int_drive: u16,
    pub ext_drive: u16,
    /// The machine has SuperDrive-style floppy drives (numbers 4 and up).
    pub superdrive: bool,
    /// The driver's current drive number.
    pub drive: u16,
    /// Index of the most recent sense query (diagnostics).
    pub last_q: u8,
    /// State of the external drive's media.
    pub ext: ExtDrive,
    /// A disk is in the internal drive.
    pub disk_present: bool,
    /// The inserted disk is write protected.
    pub write_protected: bool,
    /// The inserted disk is double sided (800K).
    pub double_sided: bool,
    /// Disk-switched flag: set on insertion, cleared by a reset command.
    pub disk_switched: bool,
    /// Sense queries seen (diagnostics): (ca2 ca1 ca0 sel) nibbles.
    pub sense_log: Vec<u8>,
    /// Count of each sense query (diagnostics).
    pub sense_count: [u32; 16],
    /// Recent accesses: (n, value, sel) (diagnostics ring).
    pub trace: Vec<(u8, u8, bool)>,
    /// The IWM's drive-select line alone picks the drive (the 128K and
    /// 512K: set selects the external drive), not the driver's number.
    #[serde(default)]
    pub line_selects_drive: bool,
    /// Drive-installed probes: (PA4 internal selected, IWM drive-select line).
    pub installed_probes: Vec<(bool, bool)>,
    /// LSTRB drive commands seen: (command index, PA4, drive-select line).
    pub drive_commands: Vec<(u8, bool, bool)>,
}

impl Iwm {
    pub fn new() -> Self {
        Self::default()
    }

    fn touch(&mut self, n: u8) {
        let line = (n >> 1) & 7;
        if n & 1 != 0 {
            self.lines |= 1 << line;
        } else {
            self.lines &= !(1 << line);
        }
        // Raising LSTRB (ph3) latches a drive control command.
        if n == 7 {
            self.drive_command();
        }
    }

    /// The IWM's drive-select line (set: the second drive), which the Mac II
    /// family uses instead of the SE's VIA bit.
    pub fn drive_line(&self) -> bool {
        self.lines & 0x20 != 0
    }

    fn drive_command(&mut self) {
        let q = u8::from(self.lines & 4 != 0) << 3
            | u8::from(self.lines & 2 != 0) << 2
            | u8::from(self.lines & 1 != 0) << 1
            | u8::from(self.sel);
        if self.drive_commands.len() >= 200 {
            self.drive_commands.remove(0);
        }
        self.drive_commands
            .push((q, self.internal_selected, self.lines & 0x20 != 0));
        if q == 0x2 {
            // Reset the disk-switched flag.
            self.disk_switched = false;
        }
    }

    /// The selected drive sense line (true = high) for the current state.
    fn sense(&mut self) -> bool {
        let ca0 = self.lines & 1 != 0;
        let ca1 = self.lines & 2 != 0;
        let ca2 = self.lines & 4 != 0;
        let q = u8::from(ca2) << 3 | u8::from(ca1) << 2 | u8::from(ca0) << 1 | u8::from(self.sel);
        self.sense_count[usize::from(q)] += 1;
        self.last_q = q;
        if self.sense_log.len() < 256 {
            self.sense_log.push(q);
        }
        if q == 0xE && self.installed_probes.len() < 64 {
            self.installed_probes
                .push((self.internal_selected, self.lines & 0x20 != 0));
        }
        let motor_off = self.lines & 0x10 == 0;
        // Index = CA2<<3 | CA1<<2 | CA0<<1 | SEL, as the SE ROM's Sony driver
        // numbers them (derived from its Prime and drive-detect code). Lines
        // whose meaning we have not needed read as 0 so wait loops (e.g. for
        // a step to finish) complete immediately.
        let on_ext = if self.line_selects_drive {
            self.lines & 0x20 != 0
        } else {
            self.ext_drive != 0 && self.drive == self.ext_drive
        };
        let (present, wp, dbl) = if on_ext {
            (
                self.ext.disk_present,
                self.ext.write_protected,
                self.ext.double_sided,
            )
        } else {
            (self.disk_present, self.write_protected, self.double_sided)
        };
        match q {
            0x1 => !present, // disk in place: 0 = present
            0x3 => !wp,      // write protect: 0 = protected
            // SuperDrive-style disk in place (drives 4 and up): 1 = present.
            0x4 => present && self.superdrive && self.drive >= 4,
            0x8 => motor_off,                                   // motor: 0 = on
            0xC => dbl || (self.superdrive && self.drive >= 4), // two-sided
            // Drive installed (drives 1-3: 0 = present; the SuperDrive-style
            // numbers 4 and up read 1 when present).
            0xE if on_ext && self.line_selects_drive => !self.ext_present,
            0xE if on_ext => self.ext_present == (self.drive >= 4),
            0xE => !self.internal_selected,
            // Probe of "drive 6" for an external SuperDrive port.
            0xA if self.drive == 6 => self.ext_present,
            _ => false,
        }
    }

    /// Insert a disk in the external drive (connecting the drive).
    pub fn set_ext_disk(&mut self, double_sided: bool, write_protected: bool) {
        self.ext_present = true;
        self.ext = ExtDrive {
            disk_present: true,
            double_sided,
            write_protected,
        };
    }

    /// Insert (or remove, with `None`) a disk.
    pub fn set_disk(&mut self, inserted: bool, double_sided: bool, write_protected: bool) {
        self.disk_present = inserted;
        self.double_sided = double_sided;
        self.write_protected = write_protected;
        self.disk_switched = true;
    }

    pub fn read(&mut self, n: u8) -> u8 {
        self.touch(n & 0xF);
        let q6 = self.lines & 0x40 != 0;
        let q7 = self.lines & 0x80 != 0;
        let motor = self.lines & 0x10 != 0;
        let v = match (q6, q7) {
            // Status: bit 7 = sense line, bit 5 = motor, bits 4:0 = mode.
            (true, false) => {
                u8::from(self.sense()) << 7 | u8::from(motor) << 5 | (self.mode & 0x1F)
            }
            // Write handshake: ready for data, no underrun; bits 5-0 are
            // unused and read as 1 (the LC III's ROM takes a handshake
            // without them for a machine with no floppy controller).
            (false, true) => 0xFF,
            // Data register: nothing under the head.
            _ => 0,
        };
        if self.trace.len() >= 200 {
            self.trace.drain(..100);
        }
        if self.trace.last() != Some(&(n & 0xF, v, self.sel)) {
            self.trace.push((n & 0xF, v, self.sel));
        }
        v
    }

    pub fn write(&mut self, n: u8, val: u8) {
        self.touch(n & 0xF);
        if self.lines & 0xC0 == 0xC0 && !self.lines & 0x10 != 0 {
            self.mode = val;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iwm_status_reports_motor_and_disk_sense() {
        let mut i = Iwm::new();
        i.internal_selected = true;
        i.read(13); // q6 on
        i.read(14); // q7 off -> status
        i.read(9); // motor on
        assert_eq!(i.read(13) & 0x20, 0x20);
        // Disk-in-place sense (SEL=1, CA=000): high with no disk, low with one.
        i.sel = true;
        for n in [0, 2, 4] {
            i.read(n); // ph0-ph2 off
        }
        i.read(13);
        assert_eq!(i.read(14) & 0x80, 0x80);
        i.set_disk(true, true, false);
        assert_eq!(i.read(14) & 0x80, 0);
    }

    /// The write handshake register (q6 low, q7 high): ready, no underrun,
    /// and the unused bits 5-0 read as 1, which the LC III's ROM checks
    /// before it believes there is a floppy controller.
    #[test]
    fn iwm_handshake_reads_its_unused_bits_as_ones() {
        let mut i = Iwm::new();
        i.read(15); // q7 on
        assert_eq!(i.read(12), 0xFF); // q6 off -> handshake
    }
}
