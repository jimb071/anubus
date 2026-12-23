//! 68k Macintosh hardware: the compact Macs (128K, 512K, Plus, SE,
//! Classic) here, the IIci in `mac2` and the Quadra 700 in `quadra700`.

pub mod bus;
pub mod mac2;
pub mod media68k;
pub mod q630;
pub mod quadra700;

use bus::SeBus;
use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_cpu_68k::Cpu;
use mac_devices::via6522::{IRQ_CA1, IRQ_CA2};
pub use media68k::Guest68k;

pub const SCREEN_W: u32 = 512;
pub const SCREEN_H: u32 = 342;
pub const SCREEN_STRIDE: u32 = SCREEN_W / 8;
pub const SCREEN_BYTES: usize = (SCREEN_STRIDE * SCREEN_H) as usize;
/// 7.8336 MHz CPU clock.
pub const CPU_HZ: u32 = 7_833_600;
/// Video frame rate is ~60.15 Hz.
pub const CYCLES_PER_FRAME: u32 = 130_240;

/// Machine presets: hardware is shared; they differ by ROM-specific entry
/// points used for the floppy HLE and boot pacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Model {
    /// Macintosh SE (256 KB ROM, 800K floppy).
    Se,
    /// Macintosh Classic (SuperDrive: reads 800K and 1.44 MB disks).
    Classic,
    /// Macintosh 128K or 512K (the RAM size says which): 64 KB ROM, 400K
    /// single-sided drives, the keyboard on the VIA's shift register and
    /// the quadrature mouse on the SCC; no SCSI, no ADB.
    Mac128K,
    /// Macintosh Plus: the 128K and 512K's board with a 128 KB ROM, 800K
    /// drives, the NCR 5380 SCSI chip, the M0110A keyboard (arrows and
    /// keypad) and 1, 2, 2.5 or 4 MB of RAM.
    MacPlus,
    /// Macintosh SE FDHD: the SE's board with the SWIM and the 1.44 MB
    /// SuperDrive, and its own 256 KB ROM (`B306E171`). Its floppy drives
    /// are modelled ([`mac_devices::Swim`]): the ROM's own `.Sony` driver
    /// runs them, with no hooks (docs/compact-macs.md).
    SeFdhd,
}

impl Model {
    /// Entry of the `.Sony` driver's Prime routine in this model's ROM.
    /// The ROM the `.Sony` hook addresses below were found in.
    const fn hle_roms(self) -> &'static [u32] {
        match self {
            Model::Se => &[0xB2E3_62A8],
            Model::Classic => &[0xA49F_9914],
            // The SWIM and its drives are real: the ROM's driver runs.
            Model::SeFdhd => &[],
            // Both 64 KB ROMs (the 128K's first and the later one, which
            // fixed bugs) have the driver at the same addresses.
            Model::Mac128K => &[0x28BA_61CE, 0x28BA_4E50],
            // The three Plus ROMs have the driver at the same addresses.
            Model::MacPlus => &[0x4D1E_EEE1, 0x4D1E_EAE1, 0x4D1F_8172],
        }
    }

    const fn sony_prime(self) -> u32 {
        match self {
            Model::Se => 0x0043_4A12,
            Model::Classic | Model::SeFdhd => 0x0043_4B7C,
            // The entry ($40181C) jumps through JDiskPrime ($226).
            Model::Mac128K => 0x0040_1822,
            // Header at $417D30; the entry ($41806A) jumps through
            // JDiskPrime ($226), as on the SE.
            Model::MacPlus => 0x0041_8070,
        }
    }

    /// Start of the `.Sony` driver's Control routine proper (the entry is a
    /// patch vector; this is entry + 6, like `sony_prime`).
    const fn sony_control(self) -> u32 {
        match self {
            Model::Se => 0x0043_487C,
            Model::Classic | Model::SeFdhd => 0x0043_48AA,
            // The entry ($40176A) jumps through JDiskControl ($242).
            Model::Mac128K => 0x0040_1770,
            // The entry ($417F12) jumps through JDiskControl ($242).
            Model::MacPlus => 0x0041_7F18,
        }
    }

    /// Where the driver finishes a request (loads D0 into the IODone path).
    const fn sony_epilogue(self) -> u32 {
        match self {
            Model::Se => 0x0043_4826,
            Model::Classic | Model::SeFdhd => 0x0043_4854,
            // Stores DskErr, clears the driver's busy flag, jumps to IODone.
            Model::Mac128K => 0x0040_1756,
            // The SE's finish, byte for byte (`tst.w d0` ... `JIODone`).
            Model::MacPlus => 0x0041_7EE0,
        }
    }

    /// First instruction of the ROM's flashing-disk-icon draw routine.
    const fn icon_draw(self) -> u32 {
        match self {
            Model::Se | Model::Classic | Model::SeFdhd => 0x0040_0F1E,
            // Not looked for: the first read of the disk ends the fast boot.
            // The Plus has no copy of the SE's routine.
            Model::Mac128K | Model::MacPlus => 1,
        }
    }

    /// Drive number of the internal floppy drive (the SuperDrive in the
    /// Classic is installed as drive 4).
    const fn internal_drive(self) -> u16 {
        match self {
            // The SE FDHD's driver numbers the drives it finds from 1.
            Model::Se | Model::Mac128K | Model::MacPlus | Model::SeFdhd => 1,
            Model::Classic => 4,
        }
    }

    /// Drive number of the external floppy drive.
    const fn external_drive(self) -> u16 {
        match self {
            Model::Se | Model::Mac128K | Model::MacPlus | Model::SeFdhd => 2,
            Model::Classic => 5,
        }
    }

    /// Largest floppy the drive accepts, in bytes.
    pub const fn max_floppy_bytes(self) -> usize {
        match self {
            Model::Se | Model::MacPlus => 800 * 1024,
            Model::Classic | Model::SeFdhd => 1_474_560,
            Model::Mac128K => 400 * 1024,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Mac68k {
    pub model: Model,
    pub cpu: Cpu,
    pub bus: SeBus,
    /// Cycles run past the end of the previous frame.
    frame_carry: u32,
    second_accum: u32,
    pub frames: u64,
    /// Sony driver requests served (trap, drive, position, count, buffer).
    #[serde(skip)]
    pub sony_log: Vec<(u16, u16, u32, u32, u32)>,
    /// The ROM has started drawing the "insert disk" icon.
    pub icon_shown: bool,
    audio: Vec<i16>,
    /// A second floppy waiting for the Finder to start (see `queue_floppy2`).
    pending_floppy2: Option<Vec<u8>>,
    /// A disk for the internal drive waiting for the Finder (see
    /// `queue_floppy`; not in save states).
    #[serde(skip)]
    pending_floppy1: Option<Vec<u8>>,
    /// A floppy eject waiting for a safe moment (drive number).
    pending_eject: Option<u16>,
    /// Frames the pending eject has been waiting.
    eject_wait: u32,
    /// A disk waiting to go into a drive that was just emptied (slot, image, frames to wait).
    pending_swap: Option<(u8, Vec<u8>, u32)>,
    /// Disks that left a drive, with everything the guest wrote up to the
    /// moment it left (index 0 = internal, 1 = external): see [`Mac68k::take_ejected`].
    ejected: [Option<Vec<u8>>; 2],
    /// Frame at which the Finder was first seen running.
    finder_seen: Option<u64>,
    /// 0 = waiting for the Finder, 1 = armed (next event call), 2 = done.
    scsi_mount: u8,
    /// D0 of the last `_Eject` run by `eject_floppy` (diagnostics).
    pub eject_result: Option<i32>,
    /// Times the ADB scan was nudged back to a device with input.
    pub adb_unwedged: u32,
    /// `.Sony` Control calls seen (drive, csCode), diagnostics.
    #[serde(skip)]
    pub control_log: Vec<(u16, u16)>,
    /// The SE: whether the disk in each drive (internal, external) was
    /// formatted two-sided by the Mac, from the format request; `None`
    /// until then (its size decides). See `keep_two_side_format`.
    #[serde(skip)]
    two_sided: [Option<bool>; 2],
    /// Times the guest restarted itself (its `Ticks` counter went back to
    /// zero) since power-on or the last reset: a restart loop shows here.
    pub restarts: u32,
    last_ticks: u32,
    /// 512-byte sectors moved by the floppy driver: `[drive 1 or 2][read, write]`.
    pub fd_io: [[u64; 2]; 2],
}

pub use mac_devices::rtc::{classic_index, migrate_pram, pram_is_valid};

/// Frames a requested eject waits for the guest before the disk is forced out.
const EJECT_PATIENCE: u32 = 90;
/// Frames a swapped-out drive stays empty before the new disk goes in.
const SWAP_GAP: u32 = 30;

/// Seconds between the Mac epoch (1904-01-01) and the Unix epoch.
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

/// Save-state file magic and layout version.
const STATE_MAGIC: &[u8; 8] = b"MACSAVE\x01";

/// Cheap identity of a ROM image (so a state is not loaded into a machine
/// with another ROM).
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter().enumerate().fold(rom.len() as u32, |a, (i, &b)| {
        a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
    })
}

impl Mac68k {
    /// The whole machine as bytes: CPU registers, RAM, VIA, SCC, IWM, NCR
    /// 5380 (with the SCSI disk images), ADB, RTC and PRAM, floppies, and the
    /// glue state. Loading it into a machine with the same model and ROM
    /// continues exactly where this one is.
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = STATE_MAGIC.to_vec();
        out.push(match self.model {
            Model::Se => 0,
            Model::Classic => 1,
            Model::Mac128K => 2,
            Model::MacPlus => 3,
            Model::SeFdhd => 4,
        });
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        out.extend(postcard::to_stdvec(self).expect("state serializes"));
        out
    }

    /// Replace the machine's state with one from [`Mac68k::save_state`].
    /// Leaves the machine untouched on error.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let head = STATE_MAGIC.len() + 5;
        mac_core::state::strip_magic(data, STATE_MAGIC)?;
        if data.len() < head {
            return Err("damaged state: truncated".into());
        }
        let model = match data[STATE_MAGIC.len()] {
            0 => Model::Se,
            1 => Model::Classic,
            2 => Model::Mac128K,
            3 => Model::MacPlus,
            4 => Model::SeFdhd,
            n => return Err(format!("damaged state: unknown model {n}")),
        };
        if model != self.model {
            return Err(format!(
                "the state is from a Macintosh {model:?}, this machine is a {:?}",
                self.model
            ));
        }
        let sum = u32::from_le_bytes(data[head - 4..head].try_into().expect("4 bytes"));
        if sum != rom_sum(&self.bus.rom) {
            return Err("the state was saved with a different ROM".into());
        }
        let mut new: Mac68k =
            postcard::from_bytes(&data[head..]).map_err(|e| format!("damaged state: {e}"))?;
        new.bus.rom = std::mem::take(&mut self.bus.rom);
        // A state from a build that kept the traditional PRAM bytes at $00.
        mac_devices::rtc::migrate_pram(&mut new.bus.rtc.pram);
        *self = new;
        Ok(())
    }

    /// A Macintosh SE with the given 256 KB ROM and RAM size (power of two,
    /// up to 4 MB).
    pub fn new_se(rom: Vec<u8>, ram_size: usize) -> Self {
        Self::new(Model::Se, rom, ram_size)
    }

    /// A Macintosh Classic (the SE-family bus with the Classic ROM).
    pub fn new_classic(rom: Vec<u8>, ram_size: usize) -> Self {
        Self::new(Model::Classic, rom, ram_size)
    }

    pub fn new(model: Model, rom: Vec<u8>, ram_size: usize) -> Self {
        let mut m = Mac68k {
            model,
            cpu: Cpu::new(),
            bus: match model {
                Model::Mac128K => SeBus::new_original(rom, ram_size),
                Model::MacPlus => SeBus::new_plus(rom, ram_size),
                Model::Se | Model::Classic | Model::SeFdhd => SeBus::new(rom, ram_size),
            },
            frame_carry: 0,
            second_accum: 0,
            frames: 0,
            sony_log: Vec::new(),
            icon_shown: false,
            audio: Vec::new(),
            pending_floppy2: None,
            pending_floppy1: None,
            pending_eject: None,
            eject_wait: 0,
            pending_swap: None,
            ejected: [None, None],
            finder_seen: None,
            scsi_mount: 0,
            eject_result: None,
            adb_unwedged: 0,
            control_log: Vec::new(),
            two_sided: [None; 2],
            restarts: 0,
            last_ticks: 0,
            fd_io: [[0; 2]; 2],
        };
        m.bus.iwm.int_drive = model.internal_drive();
        m.bus.iwm.ext_drive = model.external_drive();
        m.bus.iwm.superdrive = matches!(model, Model::Classic | Model::SeFdhd);
        m.bus.iwm.line_selects_drive = matches!(model, Model::Mac128K | Model::MacPlus);
        if model == Model::SeFdhd {
            // An internal SuperDrive on the upper cable (PA4 high) and a
            // place for an external one, connected when a disk is first
            // meant for it (`connect_external_drive`).
            let mut swim = mac_devices::Swim::new(CPU_HZ);
            swim.pa4_selects_internal = true;
            swim.drives[0] = mac_devices::floppy::FloppyDrive::new(true);
            swim.drives[1] = mac_devices::floppy::FloppyDrive {
                connected: false,
                ..mac_devices::floppy::FloppyDrive::new(true)
            };
            m.bus.swim = Some(swim);
        }
        m.reset();
        m
    }

    /// The SWIM's drives, on a machine that has them (the SE FDHD).
    pub fn swim(&self) -> Option<&mac_devices::Swim> {
        self.bus.swim.as_ref()
    }

    /// Disks the SWIM's drives pushed out are kept as ejected disks.
    fn collect_swim_ejects(&mut self) {
        for slot in 0..2 {
            if let Some(image) = self.bus.swim_ejected[slot].take() {
                self.ejected[slot] = Some(image);
            }
        }
    }

    /// Mount a disk image (raw, or Disk Copy 4.2) in the internal drive.
    /// Disks larger than the drive can read are refused unless `force` (used
    /// to mount a raw HFS volume such as a 2 MB `.hfv` through the floppy
    /// path). Returns whether the disk was mounted.
    pub fn mount_floppy(&mut self, image: Vec<u8>, force: bool) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if !force && disk.data.len() > self.model.max_floppy_bytes() {
            return false; // this drive cannot read the disk (e.g. 1.44 MB in an SE)
        }
        let double = disk.data.len() >= 800 * 1024;
        self.bus.iwm.set_disk(true, double, false);
        if let Some(swim) = self.bus.swim.as_mut() {
            swim.insert_disk(0, disk.data.len(), false);
        }
        // A disk put in by hand replaces one waiting for the Finder.
        self.pending_floppy1 = None;
        self.two_sided[0] = None; // a new disk: its size says, until formatted
        self.bus.floppy = Some(disk.data);
        true
    }

    /// Mount a disk image in the external floppy drive (connecting it).
    /// The external drive reads what the model's internal drive reads. Returns whether it mounted.
    pub fn mount_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > self.model.max_floppy_bytes() {
            return false;
        }
        self.bus
            .iwm
            .set_ext_disk(disk.data.len() >= 800 * 1024, false);
        if let Some(swim) = self.bus.swim.as_mut() {
            swim.drives[1].connected = true;
            swim.insert_disk(1, disk.data.len(), false);
        }
        self.two_sided[1] = None;
        self.bus.floppy2 = Some(disk.data);
        true
    }

    /// Hold a disk for the external drive until the Finder is running, then
    /// insert it, as a person would. (A disk present at power-on is tried as
    /// a boot disk and ejected by the ROM when it has no System.) Returns
    /// false if the drive cannot read the image.
    pub fn queue_floppy2(&mut self, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > self.model.max_floppy_bytes() {
            return false;
        }
        self.connect_external_drive(); // the drive is connected, just empty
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
        if disk.data.len() > self.model.max_floppy_bytes() {
            return false;
        }
        self.pending_floppy1 = Some(image);
        true
    }

    /// True once the Finder is the running application (`CurApName`, $910).
    pub fn finder_running(&mut self) -> bool {
        use mac_cpu_68k::Bus;
        (0..7).all(|i| self.bus.read8(0x910 + i) == b"Finder"[i as usize])
    }

    /// Set the real-time clock from a Unix timestamp (the clock counts
    /// seconds since 1904-01-01, which is what the ROM reads at boot).
    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.bus.rtc.seconds = (unix_secs + MAC_EPOCH_OFFSET) as u32;
    }

    /// Re-arm the ADB mouse (drop queued motion, release the button); the
    /// desktop does this whenever it captures or releases the host mouse.
    pub fn mouse_rearm(&mut self) {
        self.bus.adb.mouse_rearm();
    }

    /// Connect the external floppy drive (empty) so the driver registers it
    /// at boot and a disk can be inserted later.
    pub fn connect_external_drive(&mut self) {
        self.bus.iwm.ext_present = true;
        if let Some(swim) = self.bus.swim.as_mut() {
            swim.drives[1].connected = true;
        }
    }

    /// The disk in floppy drive `slot` (1 = internal, 2 = external), if any.
    pub fn floppy_data(&self, slot: u8) -> Option<&[u8]> {
        match slot {
            1 => self.bus.floppy.as_deref(),
            _ => self.bus.floppy2.as_deref(),
        }
    }

    /// Insert a disk into floppy drive `slot` right now (hot insert).
    /// Returns false if the drive cannot read the image.
    pub fn insert_floppy_now(&mut self, slot: u8, image: Vec<u8>) -> bool {
        if slot == 1 {
            self.mount_floppy(image, false)
        } else {
            self.mount_floppy2(image)
        }
    }

    /// Eject the disk in floppy drive `slot`: the Mac OS is asked to eject
    /// (`_Eject`, which unmounts the volume) the next time the running
    /// program calls the event manager; the media leaves the drive then.
    /// Returns the drive number the request was made for.
    pub fn eject_floppy(&mut self, slot: u8) -> u16 {
        let drive = if slot == 1 {
            self.model.internal_drive()
        } else {
            self.model.external_drive()
        };
        self.pending_eject = Some(drive);
        self.eject_wait = 0;
        drive
    }

    /// The final contents of the disk that last left floppy drive `slot`
    /// (1 or 2), once: the guest writes the volume's last blocks while it
    /// unmounts, after the frontend's own snapshot.
    pub fn take_ejected(&mut self, slot: u8) -> Option<Vec<u8>> {
        self.collect_swim_ejects();
        self.ejected[usize::from(slot != 1)].take()
    }

    /// Take the disk out of floppy drive `slot` right now, whatever the guest
    /// is doing (for instance sitting in a modal "Please insert the disk"
    /// dialog, where no polite `_Eject` can run). The drive reports no disk
    /// from this moment; a stale volume the guest still has mounted stays
    /// until the disk comes back or the guest dismisses the prompt.
    pub fn force_eject(&mut self, slot: u8) {
        let drive = if slot == 1 {
            self.model.internal_drive()
        } else {
            self.model.external_drive()
        };
        if self.pending_eject == Some(drive) {
            self.pending_eject = None;
        }
        self.remove_media(drive);
    }

    /// Replace the disk in floppy drive `slot` with `image`: the disk in the
    /// drive is ejected (see [`Mac68k::eject_floppy`]; forced out if the guest
    /// cannot serve the request) and the new disk goes in a few frames later, as a person's hands would take (the Sony driver has to see the
    /// drive empty to notice a new disk; swapping within one instant would
    /// look like the same disk). Returns false, changing nothing, when the
    /// drive cannot read the image.
    pub fn swap_floppy(&mut self, slot: u8, image: Vec<u8>) -> bool {
        let Ok(disk) = mac_core::DiskImage::from_bytes(&image) else {
            return false;
        };
        if disk.data.len() > self.model.max_floppy_bytes() {
            return false;
        }
        if self.floppy_data(slot).is_some() {
            // The guest unmounts the old volume at its next event call; a
            // guest that cannot (modal dialog) has the disk forced out after
            // a moment. The new disk goes in once the drive is empty.
            self.eject_floppy(slot);
            self.pending_swap = Some((slot, image, SWAP_GAP));
        } else {
            return self.insert_floppy_now(slot, image);
        }
        true
    }

    /// True when the CPU is about to execute `_GetNextEvent` or `_WaitNextEvent`:
    /// the Toolbox is idle there, so a trap can be run safely.
    fn at_event_call(&mut self) -> bool {
        use mac_cpu_68k::Bus;
        matches!(self.bus.read16(self.cpu.pc), 0xA860 | 0xA970)
    }

    /// Run `_UnmountVol` (A00E) then `_Eject` (A017) for `drive` from
    /// outside the program (like dragging the disk to the Trash), then make
    /// sure the media is gone.
    fn run_eject(&mut self, drive: u16) {
        for trap in [0xA00Eu16, 0xA017] {
            let result = self.run_os_trap(trap, drive);
            if trap == 0xA017 {
                self.eject_result = Some(result);
            }
        }
        if self.finish_cd_eject(drive) {
            return;
        }
        // The SE FDHD's driver ejected the disk itself.
        self.collect_swim_ejects();
        self.remove_media(drive);
    }

    /// Run a file-system OS trap with a parameter block whose `ioVRefNum`
    /// is `vref`, returning D0. The interrupted state is restored.
    fn run_os_trap(&mut self, trap: u16, vref: u16) -> i32 {
        self.run_trap(trap, 0, Some(vref), 0)
    }

    /// Run OS trap `trap` from outside the program, with a zeroed parameter
    /// block in A0 (its `ioVRefNum` set to `vref`) when `vref` is given, else
    /// with `a0` as given. Returns D0; the interrupted state is restored.
    fn run_trap(&mut self, trap: u16, d0: u32, vref: Option<u16>, a0: u32) -> i32 {
        use mac_cpu_68k::Bus;
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let handler = self.bus.read32(0x400 + 4 * u32::from(trap & 0xFF)) & 0x00FF_FFFF;
        // Return address and parameter block (80 bytes, zeroed) on the stack.
        let sp = self.cpu.a[7].wrapping_sub(84);
        for i in 0..84 {
            self.bus.write8(sp + i, 0);
        }
        self.bus.write32(sp, SENTINEL);
        self.cpu.a[7] = sp;
        self.cpu.a[0] = a0;
        if let Some(v) = vref {
            self.bus.write16(sp + 4 + 22, v);
            self.cpu.a[0] = sp + 4;
        }
        self.cpu.d[0] = d0;
        self.cpu.d[1] = u32::from(trap);
        self.cpu.pc = handler;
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

    /// Mount the volumes of SCSI drives the boot did not mount (`_MountVol`
    /// on each unmounted fixed drive; the Finder then shows the volume).
    /// The ROM tries every SCSI disk as a boot disk and unmounts the ones
    /// without a System, and nothing mounts them afterwards. Returns the
    /// (drive, MountVol result) pairs.
    pub fn mount_scsi_volumes(&mut self) -> Vec<(u16, i32)> {
        let mut out = Vec::new();
        for drive in self.unmounted_fixed_drives() {
            let r = self.run_trap(0xA00F, 0, Some(drive), 0);
            out.push((drive, r));
        }
        out
    }

    /// The ROM's ADB manager can end up polling one empty address forever
    /// while input waits (its scan position is only advanced by replies that
    /// the transceiver model cannot always give in the order it expects).
    /// When the same command repeats many times with input pending, steer the
    /// ROM's SRQ scan to the device that has data.
    ///
    /// The ADB manager keeps its state in globals at `($CF8)`: byte +348
    /// (`$15C`) is the last command sent and +364 (`$16C`) the next address to
    /// poll. While an SRQ is flagged the manager recomputes the next address
    /// as the one after the last command's address (looking at the bitmap at
    /// +334, all ones here), and an aborted command restores the last command
    /// from +366 (`$16E`). A scan that keeps re-probing one empty address
    /// therefore only moves when the *last command* is changed: pretend it was
    /// addressed to the device before the one with data.
    fn unwedge_adb(&mut self) {
        use mac_cpu_68k::Bus;
        const STUCK_AFTER: u32 = 12;
        if self.bus.adb.repeats < STUCK_AFTER {
            return;
        }
        let Some(addr) = self.bus.adb.pending_input_address() else {
            return;
        };
        self.bus.adb.repeats = 0;
        self.adb_unwedged += 1;
        let g = self.bus.read32(0xCF8) & 0x00FF_FFFF;
        if g > 0x1000 && g < 0x40_0000 {
            let before = (addr.wrapping_sub(1) & 0x0F) << 4 | 0x0C;
            self.bus.write8(g + 0x15C, before);
            self.bus.write8(g + 0x16E, before);
            self.bus.write8(g + 0x16C, addr);
        }
    }

    /// Notice the guest restarting itself: the `Ticks` low-memory counter
    /// ($16A) only ever counts up, so a drop after it had been running for a
    /// couple of seconds is a restart.
    fn watch_restarts(&mut self) {
        use mac_cpu_68k::Bus;
        let t = self.bus.read32(0x16A);
        // Only a plausible count (under 2^24 ticks, three days) is
        // compared and kept: a restart through the memory test passes
        // `$6DB6DB6D` through `Ticks` before it starts again at 0, and
        // keeping that value hid the drop that followed (an SE's Restart
        // was not counted, and nor would a restart loop have been).
        if t < 0x0100_0000 {
            if t + 120 < self.last_ticks {
                self.restarts += 1;
                // The restarted System leaves the same SCSI volumes
                // unmounted as the first start did: mount them again once
                // its Finder runs (this was done once per machine, so after
                // a Restart a second SCSI disk was gone from the desktop).
                // The memory test and the ROM have rewritten low memory by
                // now, so the old Finder's `CurApName` is no longer there.
                self.scsi_mount = 0;
                self.finder_seen = None;
            }
            self.last_ticks = t;
        }
    }

    /// The 256 bytes of parameter RAM (what the Control Panels store).
    pub fn pram(&self) -> &[u8; 256] {
        &self.bus.rtc.pram
    }

    /// Restore saved parameter RAM before the first frame runs.
    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.bus.rtc.pram = *pram;
    }

    /// Start from the disk at SCSI `id` (the Startup Disk control panel's
    /// choice, made from outside): the record goes into PRAM when the ROM
    /// first asks for it ([`mac_devices::rtc::Rtc::startup_record`]).
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        self.bus.rtc.startup_record = Some(mac_devices::rtc::startup_record_for_scsi(id));
    }

    /// Why the processor stopped for good (a double bus/address fault), if it did.
    pub fn fault(&self) -> Option<&'static str> {
        self.cpu
            .halted
            .then_some("the processor halted after a double bus or address error")
    }

    /// Advance the devices by `cycles` without running the CPU (tests).
    #[cfg(test)]
    fn step_frame_cycles(&mut self, cycles: u32) {
        self.bus.scc.advance(cycles);
    }

    /// Interrupt priority level seen by the CPU: the SCC (serial/LocalTalk)
    /// interrupts at level 2, the VIA at level 1.
    fn ipl(&self) -> u8 {
        if self.bus.scc.irq() {
            2
        } else {
            u8::from(self.bus.via.irq())
        }
    }

    /// Attach a hard disk image (raw 512-byte blocks) at SCSI ID `id`.
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.scsi.attach_disk(id, image);
    }

    /// True once the silent part of a cold boot is over: the ROM has either
    /// started reading the boot disk or is showing the flashing disk icon.
    /// Frontends can run unthrottled until then ("fast boot").
    pub fn boot_pacing_done(&self) -> bool {
        !self.sony_log.is_empty()
            || self.icon_shown
            || self
                .swim()
                .is_some_and(|s| s.blocks.iter().any(|d| d[0] > 0))
    }

    /// Execute one instruction and advance the hardware by its duration.
    pub fn step(&mut self) -> u32 {
        if self.cpu.pc == self.model.sony_prime() && self.hle() && self.sony_serves_drive() {
            self.serve_sony_prime();
        }
        if self.scsi_mount == 1 && self.at_event_call() {
            self.scsi_mount = 2;
            self.mount_scsi_volumes();
        }
        if self.pending_eject.is_some() && self.at_event_call() {
            if let Some(drive) = self.pending_eject.take() {
                self.run_eject(drive);
            }
        }
        if self.cpu.pc == self.model.sony_control() && self.hle() {
            self.serve_sony_control();
        }
        if self.cpu.pc == self.model.icon_draw() {
            self.icon_shown = true;
        }
        self.bus.cur_pc = self.cpu.pc;
        let c = self.cpu.step(&mut self.bus);
        self.bus.clock += u64::from(c);
        self.bus.via.advance(c);
        if self.bus.original {
            self.bus.advance_direct_input(c);
        } else {
            self.bus.advance_adb(c);
        }
        self.bus.scc.advance(c);
        self.second_accum += c;
        if self.second_accum >= CPU_HZ {
            self.second_accum -= CPU_HZ;
            self.bus.rtc.tick_second();
            self.bus.via.raise(IRQ_CA2);
        }
        self.cpu.set_ipl(self.ipl());
        c
    }

    /// `.Sony` Control calls the real driver would do with IWM timing:
    /// format (6) and verify (5) succeed at once (format blanks the image, so
    /// "Initialize" can lay down a new file system), eject (7) removes the
    /// disk. Everything else runs the real driver code.
    /// The ROM is the one the driver hooks belong to (see
    /// [`media68k::rom_id`]). With any other ROM the driver runs as it is.
    fn hle(&self) -> bool {
        self.model
            .hle_roms()
            .contains(&media68k::rom_id(&self.bus.rom))
    }

    /// Whether the floppy driver hooks (HLE) are in force: they are tied to
    /// one ROM, and with any other the driver runs as it is (for the
    /// desktop's debug console).
    pub fn hle_active(&self) -> bool {
        self.hle()
    }

    /// A disk the driver could not identify (blank media) leaves its drive
    /// queue element with size 0; give it the image size. Not on the SE:
    /// see [`Mac68k::keep_two_side_format`].
    fn fill_missing_drive_sizes(&mut self) {
        use mac_cpu_68k::Bus;
        match self.model {
            // The Plus's driver is the 800K one the SE's grew from.
            Model::Se | Model::MacPlus => return self.keep_two_side_format(),
            // The 64K ROM's driver knows its one disk size; the SE FDHD's
            // runs its real drives and keeps its own queue.
            Model::Mac128K | Model::SeFdhd => return,
            Model::Classic => {}
        }
        for (drive, len) in [
            (
                self.model.internal_drive(),
                self.bus.floppy.as_ref().map(Vec::len),
            ),
            (
                self.model.external_drive(),
                self.bus.floppy2.as_ref().map(Vec::len),
            ),
        ] {
            let Some(len) = len else { continue };
            let mut q = self.bus.read32(0x30A);
            for _ in 0..32 {
                if q == 0 || q >= 0x40_0000 {
                    break;
                }
                if self.bus.read16(q + 6) == drive {
                    if self.bus.read16(q + 12) == 0 && self.bus.read16(q + 14) == 0 {
                        self.set_drive_size(drive, (len / 512) as u32);
                    }
                    break;
                }
                q = self.bus.read32(q);
            }
        }
    }

    /// The SE's `.Sony` driver keeps, beside each drive's queue element,
    /// the drive's state that DriveStatus returns: bytes 12 and 13 of the
    /// element are `twoSideFmt` (`$FF`: the disk is formatted two-sided)
    /// and `needsFlush`, not a size. The driver learns `twoSideFmt` by
    /// reading the disk or formatting it, which it never does here (the
    /// HLE does both), so it is kept here: from the format the Mac asked
    /// for (One-Sided or Two-Sided), else from the disk's size (800K or
    /// more is two-sided). System 6's Disk Initialization package reads
    /// it to size the new volume, since this driver has no format list:
    /// with the block count written there (`$0640`, as for other
    /// drivers) it read `$06`, one-sided, and laid a 400K MFS volume on a
    /// two-sided 800K disk.
    fn keep_two_side_format(&mut self) {
        use mac_cpu_68k::Bus;
        for slot in 0..2 {
            let (drive, len) = if slot == 0 {
                (
                    self.model.internal_drive(),
                    self.bus.floppy.as_ref().map(Vec::len),
                )
            } else {
                (
                    self.model.external_drive(),
                    self.bus.floppy2.as_ref().map(Vec::len),
                )
            };
            let Some(len) = len else {
                self.two_sided[slot] = None; // the next disk is a new one
                continue;
            };
            let two = self.two_sided[slot].unwrap_or(len >= 800 * 1024);
            let mut q = self.bus.read32(0x30A);
            for _ in 0..32 {
                if q == 0 || q >= 0x40_0000 {
                    break;
                }
                if self.bus.read16(q + 6) == drive {
                    self.bus.write8(q + 12, if two { 0xFF } else { 0 });
                    break;
                }
                q = self.bus.read32(q);
            }
        }
    }

    /// Record the disk size (in blocks) in the drive queue element: the real
    /// driver could not work it out for a blank disk, and "Initialize" lays
    /// out the file system from this size.
    fn set_drive_size(&mut self, drive: u16, blocks: u32) {
        use mac_cpu_68k::Bus;
        let mut q = self.bus.read32(0x30A);
        for _ in 0..32 {
            if q == 0 || q >= 0x40_0000 {
                break;
            }
            if self.bus.read16(q + 6) == drive {
                self.bus.write16(q + 12, blocks as u16); // dQDrvSz
                self.bus.write16(q + 14, (blocks >> 16) as u16); // dQDrvSz2
                return;
            }
            q = self.bus.read32(q);
        }
    }

    /// End-of-frame event: VBlank interrupt flag (VIA CA1).
    pub fn vblank(&mut self) {
        self.frames += 1;
        if let Some(swim) = self.bus.swim.as_mut() {
            let mut disks = [self.bus.floppy.as_mut(), self.bus.floppy2.as_mut()];
            swim.sync(self.bus.clock, &mut disks);
            self.fd_io = swim.blocks;
            self.collect_swim_ejects();
        }
        if let Some((slot, image, wait)) = self.pending_swap.take() {
            if self.floppy_data(slot).is_some() {
                self.pending_swap = Some((slot, image, wait)); // not out yet
            } else if wait > 0 {
                self.pending_swap = Some((slot, image, wait - 1));
            } else {
                self.insert_floppy_now(slot, image);
            }
        }
        if let Some(drive) = self.pending_eject {
            // The polite eject needs the guest at an event call. A guest
            // stuck in a modal dialog never gets there: take the disk out.
            self.eject_wait += 1;
            if self.eject_wait > EJECT_PATIENCE {
                self.pending_eject = None;
                self.remove_media(drive);
            }
        }
        if self.scsi_mount == 0 && self.frames.is_multiple_of(30) && self.finder_running() {
            let seen = *self.finder_seen.get_or_insert(self.frames);
            if self.frames >= seen + 120 {
                self.scsi_mount = 1;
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
        if !self.bus.original {
            self.unwedge_adb();
        }
        if self.frames.is_multiple_of(15) {
            self.fill_missing_drive_sizes();
        }
        self.bus.sample_frame(&mut self.audio);
        // Frontends that never drain must not grow memory without bound.
        let max = 2 * self.audio_sample_rate() as usize;
        if self.audio.len() > max {
            self.audio.drain(..self.audio.len() - max);
        }
        self.bus.via.raise(IRQ_CA1);
        self.cpu.set_ipl(self.ipl());
    }
}

impl Guest68k for Mac68k {
    fn g8(&mut self, a: u32) -> u8 {
        mac_cpu_68k::Bus::read8(&mut self.bus, a)
    }

    fn p8(&mut self, a: u32, v: u8) {
        mac_cpu_68k::Bus::write8(&mut self.bus, a, v);
    }

    /// 24-bit addresses; the queues are in RAM (4 MB at most).
    fn link(&self, p: u32) -> Option<u32> {
        let p = p & 0x00FF_FFFF;
        (p != 0 && p < 0x40_0000).then_some(p)
    }

    fn scsi(&self) -> &mac_devices::Ncr5380 {
        &self.bus.scsi
    }

    fn scsi_mut(&mut self) -> &mut mac_devices::Ncr5380 {
        &mut self.bus.scsi
    }

    fn floppy_drives(&self) -> (u16, u16) {
        (self.model.internal_drive(), self.model.external_drive())
    }

    fn floppy_bay(&mut self) -> media68k::FloppyBay<'_> {
        media68k::FloppyBay {
            internal: &mut self.bus.floppy,
            external: &mut self.bus.floppy2,
            ejected: &mut self.ejected,
            iwm: &mut self.bus.iwm,
            swim: self.bus.swim.as_mut(),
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

    fn sony_finish(&mut self, d0: u32) {
        self.cpu.d[0] = d0;
        let sr = self.cpu.sr() & 0xF8FF;
        self.cpu.set_sr(sr);
        self.cpu.pc = self.model.sony_epilogue();
    }

    fn sony_formatted(&mut self, drive: u16, kind: u16) {
        let slot = usize::from(drive == self.model.external_drive());
        self.two_sided[slot] = Some(kind != 1);
    }

    fn sony_saw_control(&mut self, drive: u16, code: u16) {
        if self.control_log.len() < 100 {
            self.control_log.push((drive, code));
        }
    }

    fn sony_saw_prime(&mut self, trap: u16, drive: u16, pos: u32, count: u32, buf: u32) {
        if self.sony_log.len() < 200 {
            self.sony_log.push((trap, drive, pos, count, buf));
        }
    }
}

impl Machine for Mac68k {
    fn step_frame(&mut self) {
        let mut done = self.frame_carry;
        while done < CYCLES_PER_FRAME {
            done += self.step();
        }
        self.frame_carry = done - CYCLES_PER_FRAME;
        self.vblank();
        self.watch_restarts();
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        let off = self.bus.screen_offset();
        FrameBuffer {
            width: SCREEN_W,
            height: SCREEN_H,
            stride: SCREEN_STRIDE,
            format: PixelFormat::Mono1,
            data: &self.bus.ram[off..off + SCREEN_BYTES],
        }
    }

    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio);
    }

    fn audio_sample_rate(&self) -> u32 {
        22_254
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        if self.bus.original {
            self.bus.keyboard.key_event(adb_code, down);
        } else {
            self.bus.adb.key_event(adb_code, down);
        }
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        if self.bus.original {
            self.bus.mouse.moved(i32::from(dx), i32::from(dy));
        } else {
            self.bus.adb.mouse_move(i32::from(dx), i32::from(dy));
        }
    }

    fn mouse_button(&mut self, down: bool) {
        if self.bus.original {
            self.bus.mouse.button = down;
        } else {
            self.bus.adb.mouse_button(down);
        }
    }

    fn insert_floppy(&mut self, drive: usize, image: Vec<u8>) {
        if drive == 0 {
            self.mount_floppy(image, false);
        }
    }

    fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
        self.frame_carry = 0;
        self.second_accum = 0;
        self.restarts = 0;
        self.last_ticks = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_cpu_68k::Bus;

    fn fake_rom() -> Vec<u8> {
        let mut rom = vec![0u8; bus::ROM_SIZE];
        // Vectors: SSP = $2000, PC = $400010 (ROM space).
        rom[0..4].copy_from_slice(&0x2000u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x0040_0010u32.to_be_bytes());
        rom
    }

    #[test]
    fn overlay_maps_rom_at_zero_until_rom_space_touched() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        assert!(m.bus.overlay);
        assert_eq!(m.cpu.pc, 0x0040_0010);
        assert_eq!(m.bus.read32(0), 0x2000);
        // RAM writes are ignored while the overlay is up.
        m.bus.write16(0x100, 0x1234);
        m.bus.read16(0x40_0000); // first ROM-space access clears the overlay
        assert!(!m.bus.overlay);
        m.bus.write16(0x100, 0x1234);
        assert_eq!(m.bus.read16(0x100), 0x1234);
    }

    /// A restart is counted when `Ticks` starts again, also when the
    /// memory test's pattern passes through it first.
    #[test]
    fn a_restart_through_the_memory_test_is_counted() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.bus.read16(0x40_0000);
        let ticks = |m: &mut Mac68k, t: u32| {
            m.bus.write32(0x16A, t);
            m.watch_restarts();
        };
        for t in [100, 2_000, 7_190] {
            ticks(&mut m, t);
        }
        assert_eq!(m.restarts, 0);
        for t in [0x6DB6_DB6D, 0x6DB6_DB6D, 2, 22] {
            ticks(&mut m, t);
        }
        assert_eq!(m.restarts, 1, "through the pattern");
        for t in [5_000, 0, 20] {
            ticks(&mut m, t);
        }
        assert_eq!(m.restarts, 2, "straight to 0");
        ticks(&mut m, 0xFFFF_FFF0);
        ticks(&mut m, 30);
        assert_eq!(m.restarts, 2, "no drop from 20 to 30");
    }

    /// The SCSI volumes the boot leaves unmounted are mounted after the
    /// Finder starts, and again after each restart of the guest.
    #[test]
    fn a_restart_mounts_the_scsi_volumes_again() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.bus.read16(0x40_0000);
        m.bus.write32(0x16A, 7_000);
        m.watch_restarts();
        m.scsi_mount = 2;
        m.finder_seen = Some(100);
        m.bus.write32(0x16A, 0x6DB6_DB6D);
        m.watch_restarts();
        assert_eq!(m.scsi_mount, 2, "not yet: the memory test");
        m.bus.write32(0x16A, 3);
        m.watch_restarts();
        assert_eq!((m.restarts, m.scsi_mount, m.finder_seen), (1, 0, None));
    }

    /// The 128K and 512K: the overlay is VIA PA4 (ROM space does not end
    /// it), RAM is at $600000 while it is up, there is no SCSI, and a save
    /// state keeps the model.
    #[test]
    fn the_128ks_overlay_is_via_pa4_and_its_ram_is_at_6_while_it_is_up() {
        let mut rom = fake_rom();
        rom.truncate(bus::ROM_SIZE_64K);
        let mut m = Mac68k::new(Model::Mac128K, rom, 512 * 1024);
        assert!(m.bus.overlay && m.bus.original);
        assert_eq!(m.bus.read32(0), 0x2000, "ROM at 0");
        m.bus.read16(0x40_0000);
        assert!(m.bus.overlay, "the ROM space leaves the overlay up");
        assert_eq!(m.bus.read32(0x41_0000), 0x2000, "64 KB mirrored");
        m.bus.write16(0x60_0100, 0xBEEF);
        // VIA: PA4 an output, low: the overlay goes; the word is at $100.
        m.bus.write8(0xEF_E7FE, 0x10); // DDRA
        m.bus.write8(0xEF_FFFE, 0x00); // ORA
        assert!(!m.bus.overlay);
        assert_eq!(m.bus.read16(0x100), 0xBEEF);
        m.bus.write8(0xEF_FFFE, 0x10);
        assert!(m.bus.overlay, "PA4 high brings it back");
        m.bus.write8(0xEF_FFFE, 0x00);
        let errors = m.bus.bus_errors;
        m.bus.read8(0x58_0000);
        assert_eq!(m.bus.bus_errors, errors + 1, "no SCSI chip");
        assert!(!m.hle_active(), "the hooks are for the real 64K ROMs only");
        let state = m.save_state();
        let mut rom = fake_rom();
        rom.truncate(bus::ROM_SIZE_64K);
        let mut se = Mac68k::new_se(fake_rom(), 0x40_0000);
        assert!(se.load_state(&state).unwrap_err().contains("Mac128K"));
        let mut back = Mac68k::new(Model::Mac128K, rom, 512 * 1024);
        back.load_state(&state).unwrap();
        assert_eq!(back.bus.read16(0x100), 0xBEEF);
        assert_eq!(Model::Mac128K.max_floppy_bytes(), 400 * 1024);
    }

    /// The Plus: the 128K's overlay on VIA PA4 with a 128 KB ROM whose
    /// space reads 0 from $440000 (the ROM tells a 512Ke from the
    /// differing $420000 and $440000 and then looks for SCSI), the 5380
    /// at $580000, the M0110A keyboard, 2.5 MB of RAM in two banks, and
    /// save states that keep the model.
    #[test]
    fn the_plus_has_the_128ks_overlay_scsi_and_a_hole_at_440000() {
        let plus_rom = || {
            let mut rom = fake_rom();
            rom.truncate(bus::ROM_SIZE_128K);
            rom
        };
        let mut m = Mac68k::new(Model::MacPlus, plus_rom(), bus::RAM_2_5_MB);
        assert!(m.bus.overlay && m.bus.original && m.bus.plus);
        assert!(m.bus.keyboard.m0110a, "the M0110A");
        assert_eq!(m.bus.read32(0), 0x2000, "ROM at 0");
        m.bus.read16(0x40_0000);
        assert!(m.bus.overlay, "the ROM space leaves the overlay up");
        assert_eq!(m.bus.read32(0x42_0000), 0x2000, "128 KB mirrored");
        assert_eq!(m.bus.read32(0x44_0000), 0, "nothing at $440000");
        m.bus.write16(0x60_0100, 0xBEEF);
        m.bus.write8(0xEF_E7FE, 0x10); // DDRA: PA4 an output
        m.bus.write8(0xEF_FFFE, 0x00); // ORA: PA4 low, the overlay goes
        assert!(!m.bus.overlay);
        // A21 selects the bank: $600000 is bank B's first word.
        assert_eq!(m.bus.read16(0x20_0100), 0xBEEF);
        // 2 MB in bank A, 512 KB in bank B repeated up to 4 MB.
        m.bus.write16(0x1F_FFFE, 0x1111);
        m.bus.write16(0x20_0000, 0x2222);
        assert_eq!(m.bus.read16(0x28_0000), 0x2222);
        assert_eq!(m.bus.read16(0x38_0000), 0x2222);
        assert_eq!(m.bus.read16(0x1F_FFFE), 0x1111);
        let errors = m.bus.bus_errors;
        m.bus.read8(0x58_0000); // the 5380's current data
        m.bus.write8(0x58_0001 + 0x10, 0); // its initiator command
        assert_eq!(m.bus.bus_errors, errors, "the 5380 answers");
        assert!(!m.hle_active(), "the hooks are for the real ROMs only");
        let state = m.save_state();
        let mut rom = fake_rom();
        rom.truncate(bus::ROM_SIZE_64K);
        let mut mac128 = Mac68k::new(Model::Mac128K, rom, 512 * 1024);
        assert!(mac128.load_state(&state).unwrap_err().contains("MacPlus"));
        let mut back = Mac68k::new(Model::MacPlus, plus_rom(), bus::RAM_2_5_MB);
        back.load_state(&state).unwrap();
        assert_eq!(back.bus.read16(0x1F_FFFE), 0x1111);
        assert_eq!(back.bus.read16(0x38_0000), 0x2222);
        assert!(back.bus.plus && back.bus.keyboard.m0110a);
        let mut bad = state.clone();
        bad[STATE_MAGIC.len()] = 9;
        assert!(back.load_state(&bad).unwrap_err().contains("unknown model"));
        assert_eq!(Model::MacPlus.max_floppy_bytes(), 800 * 1024);
        // The screen at the top of RAM less $5900; with PA6 low, the
        // alternate one $8000 below it.
        let mut four = Mac68k::new(Model::MacPlus, plus_rom(), 0x40_0000);
        four.bus.write8(0xEF_E7FE, 0xFF); // DDRA: all outputs
        four.bus.write8(0xEF_FFFE, 0x7F);
        assert_eq!(four.bus.screen_offset(), 0x3F_A700);
        four.bus.write8(0xEF_FFFE, 0x3F);
        assert_eq!(four.bus.screen_offset(), 0x3F_2700);
        // 1 MB repeats through the 4 MB of RAM space.
        let mut one = Mac68k::new(Model::MacPlus, plus_rom(), 0x10_0000);
        one.bus.write8(0xEF_E7FE, 0x10);
        one.bus.write8(0xEF_FFFE, 0x00);
        one.bus.write16(0x200, 0x3333);
        assert_eq!(one.bus.read16(0x10_0200), 0x3333);
        assert_eq!(one.bus.read16(0x30_0200), 0x3333);
    }

    #[test]
    fn address_is_masked_to_24_bits() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.bus.read16(0x40_0000);
        m.bus.write16(0x0000_0200, 0xBEEF);
        assert_eq!(m.bus.read16(0xAB00_0200), 0xBEEF);
    }

    #[test]
    fn unmapped_space_faults_only_when_enabled() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.bus.read16(0x70_0000);
        assert!(!m.bus.take_bus_error()); // the SE returns open-bus data
        m.bus.fault_on_unmapped = true;
        m.bus.read16(0x70_0000);
        assert!(m.bus.take_bus_error());
        assert!(!m.bus.take_bus_error());
    }

    #[test]
    fn screen_buffer_follows_page_bit() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.bus.write8(0xEF_E1FE + 0x600, 0xFF); // DDRA = outputs
        m.bus.write8(0xEF_E1FE + 0x200, 0x7F);
        assert_eq!(m.bus.screen_offset(), 0x3F_A700);
        m.bus.write8(0xEF_E1FE + 0x200, 0x3F); // page2 bit (6) clear
        assert_eq!(m.bus.screen_offset(), 0x3F_2700);
    }

    /// The picture is read from the buffer the page bit selects, at every
    /// RAM size, and from the main one while the line is an input.
    #[test]
    fn the_picture_shown_is_the_buffer_the_page_bit_selects() {
        for ram in [0x10_0000usize, 0x20_0000, 0x40_0000] {
            let mut m = Mac68k::new_classic(fake_rom(), ram);
            let (main, alt) = (ram - 0x5900, ram - 0xD900);
            m.bus.ram[main] = 0xA5;
            m.bus.ram[main + SCREEN_BYTES - 1] = 0xA6;
            m.bus.ram[alt] = 0x5A;
            m.bus.ram[alt + SCREEN_BYTES - 1] = 0x5B;
            let ends = |m: &Mac68k| {
                let fb = m.framebuffer();
                assert_eq!(fb.data.len(), SCREEN_BYTES);
                (fb.data[0], fb.data[SCREEN_BYTES - 1])
            };
            // Reset: port A is all inputs and the line is pulled high.
            assert_eq!(ends(&m), (0xA5, 0xA6));
            m.bus.write8(0xEF_E1FE + 0x600, 0x40); // DDRA: the page line an output
            m.bus.write8(0xEF_E1FE + 0x200, 0x40);
            assert_eq!(ends(&m), (0xA5, 0xA6));
            m.bus.write8(0xEF_E1FE + 0x200, 0x00);
            assert_eq!(ends(&m), (0x5A, 0x5B));
            m.bus.write8(0xEF_E1FE + 0x200, 0x40);
            assert_eq!(ends(&m), (0xA5, 0xA6));
            // The two buffers do not overlap, and the alternate one ends
            // below the alternate sound buffer.
            assert!(alt + SCREEN_BYTES <= main);
            assert!(alt + SCREEN_BYTES <= ram - 0x5F00);
        }
    }

    #[test]
    fn frame_advances_vblank() {
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        m.step_frame();
        assert_eq!(m.frames, 1);
        assert_eq!(m.bus.via.ifr & IRQ_CA1, IRQ_CA1);
    }

    /// What a serial driver does, through the real bus addresses: program the
    /// ports, then write characters to the data port of channel A once the
    /// transmit buffer is empty. The bytes arrive at the sink (the printer)
    /// and the transmit-empty interrupt reaches the CPU at level 2.
    #[test]
    fn serial_bytes_written_through_the_bus_reach_the_printer_sink_and_interrupt() {
        const WR_A_CTRL: u32 = 0xBF_FFFB;
        const WR_A_DATA: u32 = 0xBF_FFFF;
        const RD_A_CTRL: u32 = 0x9F_FFFA;
        let mut m = Mac68k::new_se(fake_rom(), 0x40_0000);
        let wr = |m: &mut Mac68k, reg: u8, val: u8| {
            m.bus.write8(WR_A_CTRL, reg);
            m.bus.write8(WR_A_CTRL, val);
        };
        wr(&mut m, 4, 0x44); // x16 clock, 1 stop bit
        wr(&mut m, 5, 0x68); // 8 bits, Tx enable
        wr(&mut m, 9, 0x08); // master interrupt enable
        wr(&mut m, 1, 0x02); // Tx interrupt enable
        for &b in b"Hi" {
            // Wait for "Tx buffer empty" (RR0 bit 2), as drivers do.
            let mut spins = 0;
            while {
                m.bus.write8(WR_A_CTRL, 0);
                m.bus.read8(RD_A_CTRL) & 4 == 0
            } {
                m.step_frame_cycles(500);
                spins += 1;
                assert!(spins < 1000, "buffer never emptied");
            }
            m.bus.write8(WR_A_DATA, b);
        }
        assert_eq!(m.bus.scc.take_tx_bytes(1), b"Hi");
        m.step_frame_cycles(20_000);
        assert!(m.bus.scc.irq(), "Tx-empty interrupt pending");
        assert_eq!(m.ipl(), 2, "the SCC interrupts at level 2");
    }
}
