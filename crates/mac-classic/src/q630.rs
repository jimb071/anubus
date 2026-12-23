//! The Quadra 630 family: the Macintosh LC 580 / Performa 580CD (and the
//! Quadra 630, LC 630 and Performa 630s on the same board). A 68LC040 at
//! 33 MHz on the F108 memory controller, with the PrimeTime II I/O chip
//! (VIA1, a pseudo-VIA2, the 53C96 "TurboSCSI", EASC sound, SWIM2), Cuda for
//! ADB, PRAM and the clock, an ATA channel for the internal disk and the
//! Valkyrie video chip.
//!
//! Physical map: RAM at $0000_0000 (the ROM is overlaid there at reset until
//! the first access to $4xxx_xxxx), ROM at $4000_0000, I/O at $5000_0000
//! decoded on the low 18 address bits, the machine ID at $5FFF_FFFC, video
//! memory at $F900_0000.
//!
//! What the machine does and what was found on the way is in
//! `docs/quadra-630.md`.

use mac_core::colorfb::ColorFrame;
use mac_core::{FrameBuffer, Machine, PixelFormat};
use mac_cpu_68k::{Bus, Cpu, Variant};
use mac_devices::asc::Asc;
use mac_devices::ata::{self, AtaChannel, Drive};
use mac_devices::cuda::Cuda;
use mac_devices::ncr53c96::Ncr53c96;
use mac_devices::valkyrie::{self, Valkyrie};
use mac_devices::via6522::{IRQ_CA1, IRQ_CA2, IRQ_CB1, IRQ_CB2};
use mac_devices::{Iwm, Ncr5380, Scc, Via6522};

use crate::media68k::{FloppyBay, Guest68k};

/// 33 MHz processor clock.
pub const Q630_HZ: u32 = 33_000_000;
/// The peripherals are timed in 7.8336 MHz units (the VIA/SCC clock).
const DEV_HZ: u64 = 7_833_600;
/// 60.15 Hz frame.
const FRAME_CYCLES: u32 = Q630_HZ / 60;
/// The core counts 68020-style cycles; a 68040 retires most instructions in
/// one to three clocks.
const CYCLES_PER_CLOCK: u32 = 3;
/// Where Valkyrie's frame buffer is.
pub const VRAM_BASE: u32 = 0xF900_0000;

/// The board's machine ID ($5FFF_FFFC): the Quadra 630 and the LC 580 read
/// differently; the ROM picks its machine description from it.
pub const ID_QUADRA_630: u32 = 0xA55A_2252;
pub const ID_LC_580: u32 = 0xA55A_225A;

/// Bits of the pseudo-VIA2's port A: the slot interrupt sources (active low).
const SLOT_VBL: u8 = 0x40;
const SLOT_ATA: u8 = 0x10;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Q630Bus {
    pub ram: Vec<u8>,
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub machine_id: u32,
    pub via: Via6522,
    pub via2: Via6522,
    pub cuda: Cuda,
    pub scc: Scc,
    pub scsi: Ncr5380,
    pub esp: Ncr53c96,
    pub asc: Asc,
    pub ata: AtaChannel,
    pub video: Valkyrie,
    /// The ATA interrupt enables PrimeTime keeps at $1A100 (2 bits).
    ata_enables: u8,
    /// Slot interrupt sources (SLOT_*), active high here.
    slot_irq: u8,
    last_esp_irq: bool,
    last_asc_irq: bool,
    /// ROM overlay at $0, cleared by the first access to $4xxx_xxxx.
    overlay: bool,
    pub cur_pc: u32,
    /// The first I/O accesses nothing answered: (address, pc, value, write).
    #[serde(skip)]
    pub io_misses: Vec<(u32, u32, u32, bool)>,
    /// Accesses outside every decoded range: (address, pc).
    #[serde(skip)]
    pub unmapped: Vec<(u32, u32)>,
    /// (pc, address, value, is_write) of I/O accesses, while `io_log_limit` > 0.
    #[serde(skip)]
    pub io_log: Vec<(u32, u32, u32, bool)>,
    #[serde(skip)]
    pub io_log_limit: usize,
    #[serde(skip)]
    fault: bool,
    pub resets: u32,
}

impl Q630Bus {
    pub fn new(rom: Vec<u8>, ram: usize, machine_id: u32) -> Self {
        assert!(rom.len() >= 0x10_0000, "the Quadra 630 ROM is 1 MB");
        let mut b = Q630Bus {
            ram: vec![0; ram],
            rom,
            machine_id,
            via: Via6522::new(),
            via2: Via6522::new(),
            cuda: Cuda::new(),
            scc: Scc::new(),
            scsi: Ncr5380::default(),
            esp: Ncr53c96::new(),
            asc: Asc::new_easc(DEV_HZ as u32),
            ata: AtaChannel::new(),
            video: Valkyrie::new(),
            ata_enables: 0,
            slot_irq: 0,
            last_esp_irq: false,
            last_asc_irq: false,
            overlay: true,
            cur_pc: 0,
            io_misses: Vec::new(),
            unmapped: Vec::new(),
            io_log: Vec::new(),
            io_log_limit: 0,
            fault: false,
            resets: 0,
        };
        b.reset();
        b
    }

    pub fn reset(&mut self) {
        self.via.reset();
        // VIA1 PA: bit 7 high, the board ID pins (PA6, 4, 2, 1) low.
        self.via.pa_in = 0x80;
        self.via.pb_in = 0xFF;
        self.via2.reset();
        self.via2.pa_in = 0xFF;
        self.via2.pb_in = 0xFF;
        self.esp = Ncr53c96::new();
        self.video.reset();
        self.ata.reset();
        self.ata_enables = 0;
        self.slot_irq = 0;
        self.overlay = true;
        self.cuda.host_reset(&mut self.via);
    }

    pub fn overlay(&self) -> bool {
        self.overlay
    }

    /// The processor's interrupt level: the SCC at 4, the pseudo-VIA2 at 2,
    /// VIA1 at 1.
    pub fn ipl(&self) -> u8 {
        if self.scc.irq() {
            4
        } else if self.via2.irq() {
            2
        } else {
            u8::from(self.via.irq())
        }
    }

    fn log(&mut self, a: u32, v: u32, w: bool) {
        if self.io_log_limit > 0 && self.io_log.len() < self.io_log_limit {
            self.io_log.push((self.cur_pc, a, v, w));
        }
    }

    fn note_io_miss(&mut self, a: u32, v: u32, w: bool) {
        if self.io_misses.len() < 600 {
            self.io_misses.push((a, self.cur_pc, v, w));
        }
    }

    fn note_unmapped(&mut self, a: u32) -> u8 {
        if self.unmapped.len() < 600 {
            self.unmapped.push((a, self.cur_pc));
        }
        0
    }

    /// VIA1 changed: Cuda sees its port B and shift register.
    fn sync_cuda(&mut self) {
        if std::mem::take(&mut self.via.sr_written) {
            self.cuda.sr_written(self.via.sr);
        }
        self.cuda.pb_changed(&mut self.via);
    }

    /// The slot interrupt sources (Valkyrie's blanking, ATA) on the
    /// pseudo-VIA2's port A, active low, and a CA1 edge when one asserts.
    pub fn sync_slot_irq(&mut self) {
        let ata = self.ata.irq() && self.ata_enables & 2 != 0;
        let lines = if self.video.irq() { SLOT_VBL } else { 0 } | if ata { SLOT_ATA } else { 0 };
        let new = lines & !self.slot_irq;
        self.slot_irq = lines;
        self.via2.pa_in = 0x80 | (!lines & 0x7F);
        if new != 0 {
            self.via2.raise(IRQ_CA1);
        }
    }

    /// The 53C96's interrupt is the pseudo-VIA2's CB2 flag.
    pub fn sync_esp_irq(&mut self) {
        let irq = self.esp.irq();
        if irq && !self.last_esp_irq {
            self.via2.raise(IRQ_CB2);
        }
        self.last_esp_irq = irq;
    }

    /// The 53C96's DRQ is the pseudo-VIA2's CA2 flag, a level: the ROM's
    /// SCSI code polls it before each pseudo-DMA transfer.
    fn sync_scsi_drq(&mut self) {
        if self.esp.drq() {
            self.via2.ifr |= IRQ_CA2;
        } else {
            self.via2.ifr &= !IRQ_CA2;
        }
    }

    /// The EASC's interrupt is the pseudo-VIA2's CB1 flag.
    pub fn sync_asc_irq(&mut self) {
        let irq = self.asc.irq();
        if irq && !self.last_asc_irq {
            self.via2.raise(IRQ_CB1);
        }
        self.last_asc_irq = irq;
    }

    /// PrimeTime's ATA status: bit 7 any, bit 6 the blanking interrupt,
    /// bit 5 the ATA interrupt, the enables in the low bits.
    fn ata_status(&self) -> u8 {
        let vbl = self.video.irq();
        let ata = self.ata.irq();
        let mut v = self.ata_enables & 3;
        if vbl {
            v |= 0x40;
        }
        if ata {
            v |= 0x20;
        }
        if vbl || ata {
            v |= 0x80;
        }
        v
    }

    /// An ATA task-file register: CS0 at $1A000 (registers 4 bytes apart,
    /// the 8-bit ones in the first byte of their long word), CS1 at $1A020.
    /// Every byte of the data register's long word is a data byte: with the
    /// MMU on, the processor core reads and writes a long word a byte at a
    /// time, in order, which is the two 16-bit transfers' bytes in order.
    fn ata_reg(off: u32) -> Option<u8> {
        let r = ((off >> 2) & 7) as u8;
        match off & 0x7F {
            0x00..=0x03 => Some(0),
            0x04..=0x1F if off & 3 == 0 => Some(r),
            // CS1: alternate status / device control at index 6.
            0x38 => Some(0x16),
            _ => None,
        }
    }

    fn io_read(&mut self, a: u32) -> u8 {
        let off = a & 0x3_FFFF;
        let v = match off {
            0x0000..=0x1FFF => {
                let v = self.via.read(((off >> 9) & 0xF) as u8);
                self.sync_cuda();
                v
            }
            0x2000..=0x3FFF => {
                self.sync_slot_irq();
                self.sync_scsi_drq();
                self.via2.read(((off >> 9) & 0xF) as u8)
            }
            0xC000..=0xDFFF => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.read_data(ch)
                } else {
                    self.scc.read_ctrl(ch)
                }
            }
            0x1_0000..=0x1_00FF => self.esp.read(((off >> 4) & 0xF) as u8),
            0x1_0100..=0x1_01FF => self.esp.dma_read(),
            0x1_4000..=0x1_4FFF => self.asc.read(off & 0xFFF),
            0x1_A100..=0x1_A103 => self.ata_status(),
            0x1_A040..=0x1_A04B => {
                if off & 0xF == 1 {
                    0x20
                } else {
                    0
                }
            }
            0x1_A000..=0x1_A03F => match Self::ata_reg(off) {
                Some(r) => {
                    let v = self.ata.read(r);
                    self.sync_slot_irq();
                    v
                }
                _ => 0,
            },
            0x2_4000..=0x2_4FFF => self.video.read_dac(off & 0xFFF),
            0x2_A000..=0x2_AFFF => self.video.read_reg(off & 0xFFF),
            _ => {
                self.note_io_miss(a, 0, false);
                0
            }
        };
        self.log(a, u32::from(v), false);
        v
    }

    fn io_write(&mut self, a: u32, v: u8) {
        self.log(a, u32::from(v), true);
        let off = a & 0x3_FFFF;
        match off {
            0x0000..=0x1FFF => {
                self.via.write(((off >> 9) & 0xF) as u8, v);
                self.sync_cuda();
            }
            0x2000..=0x3FFF => self.via2.write(((off >> 9) & 0xF) as u8, v),
            0xC000..=0xDFFF => {
                let ch = ((off >> 1) & 1) as usize;
                if (off >> 2) & 1 != 0 {
                    self.scc.write_data(ch, v);
                } else {
                    self.scc.write_ctrl(ch, v);
                }
            }
            0x1_0000..=0x1_00FF => {
                self.esp.write(((off >> 4) & 0xF) as u8, v, &mut self.scsi);
                self.sync_esp_irq();
            }
            0x1_0100..=0x1_01FF => {
                self.esp.dma_write(v, &mut self.scsi);
                self.sync_esp_irq();
            }
            0x1_4000..=0x1_4FFF => self.asc.write(off & 0xFFF, v),
            0x1_A100..=0x1_A103 => {
                if off & 3 == 3 {
                    self.ata_enables = v & 3;
                    self.sync_slot_irq();
                }
            }
            0x1_A040..=0x1_A04B => {}
            0x1_A000..=0x1_A03F => {
                if let Some(r) = Self::ata_reg(off) {
                    self.ata.write(r, v);
                    self.sync_slot_irq();
                }
            }
            0x2_4000..=0x2_4FFF => self.video.write_dac(off & 0xFFF, v),
            0x2_A000..=0x2_AFFF => {
                self.video.write_reg(off & 0xFFF, v);
                self.sync_slot_irq();
            }
            _ => self.note_io_miss(a, u32::from(v), true),
        }
    }

    fn is_io(a: u32) -> bool {
        a >> 24 == 0x50
    }

    /// The ATA data register at $1A000: 16 bits on the upper half; a long
    /// word is two transfers.
    fn is_ata_data(a: u32) -> bool {
        Self::is_io(a) && a & 0x3_FFFF == 0x1_A000
    }

    fn ata_data_read16(&mut self) -> u16 {
        let hi = self.ata.read(0);
        let lo = self.ata.read(0);
        self.sync_slot_irq();
        let v = u16::from(hi) << 8 | u16::from(lo);
        self.log(0x50F1_A000, u32::from(v), false);
        v
    }

    fn ata_data_write16(&mut self, v: u16) {
        self.ata.write(0, (v >> 8) as u8);
        self.ata.write(0, v as u8);
        self.sync_slot_irq();
    }

    fn read_byte(&mut self, a: u32) -> u8 {
        match a >> 28 {
            0 => {
                if self.overlay && (a as usize) < self.rom.len() {
                    self.rom[a as usize]
                } else {
                    self.ram.get(a as usize).copied().unwrap_or(0)
                }
            }
            4 => self.rom[(a as usize) & (self.rom.len() - 1)],
            5 if a >= 0x5FFF_0000 => {
                let id = if a & !3 == 0x5FFF_FFFC {
                    self.machine_id
                } else {
                    0xA55A_2BAD
                };
                (id >> (8 * (3 - (a & 3)))) as u8
            }
            5 if Self::is_io(a) => self.io_read(a),
            0xF if a >> 20 == 0xF90 => self.video.vram[(a & 0xF_FFFF) as usize],
            _ => self.note_unmapped(a),
        }
    }

    fn write_byte(&mut self, a: u32, v: u8) {
        match a >> 28 {
            0 => {
                if let Some(b) = self.ram.get_mut(a as usize) {
                    *b = v;
                }
            }
            4 => {}
            5 if a >= 0x5FFF_0000 => {}
            5 if Self::is_io(a) => self.io_write(a, v),
            0xF if a >> 20 == 0xF90 => self.video.vram[(a & 0xF_FFFF) as usize] = v,
            _ => {
                self.note_unmapped(a);
            }
        }
    }

    /// Plain memory (RAM or ROM) containing `a..a+n`, for the fast paths.
    fn mem(&self, a: u32, n: usize) -> Option<&[u8]> {
        let i = a as usize;
        match a >> 28 {
            0 if !self.overlay && i + n <= self.ram.len() => Some(&self.ram[i..i + n]),
            0 if self.overlay && i + n <= self.rom.len() => Some(&self.rom[i..i + n]),
            4 => {
                let m = i & (self.rom.len() - 1);
                (m + n <= self.rom.len()).then(|| &self.rom[m..m + n])
            }
            _ => None,
        }
    }

    /// F108: any access to the ROM at its real address takes the overlay off.
    fn rom_touch(&mut self, a: u32) {
        if self.overlay && a >> 28 == 4 {
            self.overlay = false;
        }
    }
}

impl Bus for Q630Bus {
    fn read8(&mut self, a: u32) -> u8 {
        self.rom_touch(a);
        self.read_byte(a)
    }

    fn read16(&mut self, a: u32) -> u16 {
        self.rom_touch(a);
        if let Some(m) = self.mem(a, 2) {
            return u16::from_be_bytes([m[0], m[1]]);
        }
        if Self::is_ata_data(a) {
            return self.ata_data_read16();
        }
        if Self::is_io(a) {
            let v = self.read_byte(a);
            return u16::from(v) << 8 | u16::from(v);
        }
        u16::from(self.read_byte(a)) << 8 | u16::from(self.read_byte(a.wrapping_add(1)))
    }

    fn read32(&mut self, a: u32) -> u32 {
        self.rom_touch(a);
        if let Some(m) = self.mem(a, 4) {
            return u32::from_be_bytes([m[0], m[1], m[2], m[3]]);
        }
        if Self::is_ata_data(a) {
            let hi = u32::from(self.ata_data_read16());
            return hi << 16 | u32::from(self.ata_data_read16());
        }
        if Self::is_io(a) {
            let v = u32::from(self.read_byte(a));
            return v << 24 | v << 16 | v << 8 | v;
        }
        let hi = u32::from(self.read16(a));
        hi << 16 | u32::from(self.read16(a.wrapping_add(2)))
    }

    fn write8(&mut self, a: u32, v: u8) {
        self.write_byte(a, v);
    }

    fn write16(&mut self, a: u32, v: u16) {
        if Self::is_ata_data(a) {
            self.ata_data_write16(v);
            return;
        }
        if Self::is_io(a) {
            self.write_byte(a, if a & 1 == 0 { (v >> 8) as u8 } else { v as u8 });
            return;
        }
        self.write_byte(a, (v >> 8) as u8);
        self.write_byte(a.wrapping_add(1), v as u8);
    }

    fn write32(&mut self, a: u32, v: u32) {
        if Self::is_ata_data(a) {
            self.ata_data_write16((v >> 16) as u16);
            self.ata_data_write16(v as u16);
            return;
        }
        if Self::is_io(a) {
            self.write_byte(a, (v >> 24) as u8);
            return;
        }
        self.write16(a, (v >> 16) as u16);
        self.write16(a.wrapping_add(2), v as u16);
    }

    /// The processor's RESET instruction pulls the reset line: Cuda drops
    /// its exchange as at a hardware reset. The Mac OS restarts this way
    /// (RESET, then a jump into the ROM: the Performa CD's restore software
    /// does), and the ROM's first packets after it are polled with
    /// interrupts off; an autopoll answer or a clock reply left waiting
    /// hung them at `$408B3BC2`.
    fn reset_devices(&mut self) {
        self.resets = self.resets.wrapping_add(1);
        self.cuda.host_reset(&mut self.via);
    }

    fn take_bus_error(&mut self) -> bool {
        std::mem::take(&mut self.fault)
    }
}

/// A Quadra 630-family machine.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Quadra630 {
    pub cpu: Cpu,
    pub bus: Q630Bus,
    frame_pos: u32,
    frame_done: bool,
    dev_accum: u64,
    pub frames: u64,
    #[serde(skip)]
    audio: Vec<i16>,
    /// Restarts Cuda was asked for (the Finder's Restart).
    pub restarts: u32,
    /// A drive the guest is to unmount and eject at its next event call.
    pending_eject: Option<u16>,
    /// The floppy drive: SWIM2 is not emulated, so the drive stays empty;
    /// these only give the shared 68k disk code its shape.
    #[serde(skip)]
    floppy: [Option<Vec<u8>>; 2],
    #[serde(skip)]
    ejected: [Option<Vec<u8>>; 2],
    #[serde(skip)]
    iwm: Iwm,
    /// SCSI volumes the boot left unmounted (a second disk; the boot
    /// mounts only its own): 0 waiting for the Finder, 1 mount at the next
    /// event call, 2 done, 3 waiting to retry, 4 restarted (waiting for the
    /// old Finder's name to leave low memory). Not saved: a state loaded
    /// at the Finder looks again, and finds nothing left to mount.
    #[serde(skip)]
    scsi_mount: u8,
    #[serde(skip)]
    scsi_mount_wait: u32,
    #[serde(skip)]
    scsi_mount_passes: u32,
}

/// Names a saved state of this machine.
const STATE_MAGIC: &[u8; 8] = b"Q630SV01";

/// Cheap identity of a ROM image (states load only with the same ROM).
fn rom_sum(rom: &[u8]) -> u32 {
    rom.iter().enumerate().fold(rom.len() as u32, |a, (i, &b)| {
        a.rotate_left(5) ^ u32::from(b).wrapping_add(i as u32)
    })
}

impl Quadra630 {
    /// A Macintosh LC 580 / Performa 580CD (a 68LC040: no FPU).
    pub fn new_lc580(rom: Vec<u8>, ram: usize) -> Self {
        Self::with_id(rom, ram, ID_LC_580)
    }

    pub fn with_id(rom: Vec<u8>, ram: usize, machine_id: u32) -> Self {
        let mut m = Quadra630 {
            cpu: Cpu::with_variant(Variant::M68040),
            bus: Q630Bus::new(rom, ram, machine_id),
            frame_pos: 0,
            frame_done: false,
            dev_accum: 0,
            frames: 0,
            audio: Vec::new(),
            restarts: 0,
            pending_eject: None,
            floppy: [None, None],
            ejected: [None, None],
            iwm: Iwm::new(),
            scsi_mount: 0,
            scsi_mount_wait: 0,
            scsi_mount_passes: 0,
        };
        Machine::reset(&mut m);
        m
    }

    /// Attach a disk to the internal ATA channel (unit 0 or 1).
    pub fn attach_ata_disk(&mut self, unit: usize, image: Vec<u8>) {
        self.bus.ata.attach(unit, Drive::disk(image));
    }

    /// Attach a disk to the SCSI bus.
    pub fn attach_scsi_disk(&mut self, id: u8, image: Vec<u8>) {
        self.bus.scsi.attach_disk(id, image);
    }

    /// Run one instruction and advance the peripherals; returns clock ticks.
    pub fn step(&mut self) -> u32 {
        if self.bus.cuda.power_off {
            // Nothing runs; the frames still pass for the frontend.
            self.frames += 1;
            self.frame_done = true;
            return FRAME_CYCLES;
        }
        self.bus.cur_pc = self.cpu.pc;
        if self.pending_eject.is_some() && self.at_event_call() {
            if let Some(drive) = self.pending_eject.take() {
                self.run_eject(drive);
            }
        }
        if self.scsi_mount == 1 && self.at_event_call() {
            self.mount_next_scsi_volume();
        }
        let core = self.cpu.step(&mut self.bus);
        if std::mem::take(&mut self.bus.cuda.reset_requested) {
            // Cuda pulls the reset line: the processor starts over at the
            // reset vector; RAM and PRAM keep their contents.
            self.restarts += 1;
            Machine::reset(self);
            return 1;
        }
        let c = (core / CYCLES_PER_CLOCK).max(1);
        self.dev_accum += u64::from(c) * DEV_HZ;
        let d = (self.dev_accum / u64::from(Q630_HZ)) as u32;
        self.dev_accum %= u64::from(Q630_HZ);
        if d > 0 {
            self.bus.via.advance(d);
            self.bus.via2.advance(d);
            self.bus.cuda.advance(d, &mut self.bus.via);
            self.bus.cuda.tick_clock(d);
            self.bus.scc.advance(d);
            self.bus.asc.tick(d);
            self.bus.sync_asc_irq();
        }
        self.frame_pos += c;
        if self.frame_pos >= FRAME_CYCLES {
            self.frame_pos -= FRAME_CYCLES;
            // VIA1 CA1 is the 60.15 Hz tick; the blanking interrupt is
            // Valkyrie's, on the slot lines.
            self.bus.via.raise(IRQ_CA1);
            self.bus.video.vblank();
            self.bus.sync_slot_irq();
            for (l, r) in self.bus.asc.take_samples() {
                self.audio.push(((i32::from(l) + i32::from(r)) / 2) as i16);
            }
            self.frames += 1;
            self.frame_done = true;
            self.pace_scsi_mount();
        }
        self.cpu.set_ipl(self.bus.ipl());
        c
    }

    /// Once a frame: two seconds after the Finder starts, mount the SCSI
    /// volumes the boot left alone (as on the Quadra 700); again after a
    /// restart, once the old Finder's name has left low memory.
    fn pace_scsi_mount(&mut self) {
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

    /// One drive a pass (the Finder is busy with each new volume for a
    /// while): a disk-inserted event, the way the floppy driver reports a
    /// disk, so the Event Manager mounts it and the Finder shows it. A drive
    /// still unmounted is tried again four seconds later, eight times at
    /// most.
    fn mount_next_scsi_volume(&mut self) {
        if let Some(&drive) = self.unmounted_fixed_drives().first() {
            self.protect_cd_drive(drive);
            self.run_trap_stub(0xA02F, 7, 0xFFFF_0000 | u32::from(drive), 0, false);
        }
        self.scsi_mount_passes += 1;
        if !self.unmounted_fixed_drives().is_empty() && self.scsi_mount_passes < 8 {
            self.scsi_mount = 3;
            self.scsi_mount_wait = 0;
        } else {
            self.scsi_mount = 2;
        }
    }

    /// A CD-ROM drive's queue element is marked locked before its volume is
    /// mounted, so the File Manager treats the disc as read-only.
    fn protect_cd_drive(&mut self, drive: u16) {
        let Some(e) = self.drive_queue_element(drive) else {
            return;
        };
        let refnum = self.g16(e.wrapping_add(8)) as i16;
        let id = -33 - i32::from(refnum);
        if (0..7).contains(&id) && self.bus.scsi.is_cdrom(id as u8) {
            self.sm8(e.wrapping_sub(4), 0x80);
        }
    }

    /// Replace the machine with a state from [`Quadra630::save_state`] (same ROM).
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let rest = mac_core::state::strip_magic(data, STATE_MAGIC)?;
        let sum = rest.get(..4).ok_or("damaged state: truncated")?;
        if u32::from_le_bytes(sum.try_into().expect("4 bytes")) != rom_sum(&self.bus.rom) {
            return Err("the state was saved with a different ROM".into());
        }
        let (mut new, trailer): (Quadra630, &[u8]) =
            postcard::take_from_bytes(&rest[4..]).map_err(|e| format!("damaged state: {e}"))?;
        // The ATA disks' contents follow the machine (`Drive::image` is not
        // part of the drive's own state); states saved before there was an
        // ATA disk setting end here.
        let disks: Vec<Option<Vec<u8>>> = if trailer.is_empty() {
            Vec::new()
        } else {
            postcard::from_bytes(trailer).map_err(|e| format!("damaged state: {e}"))?
        };
        let mut disks = disks.into_iter();
        for (d, old) in new
            .bus
            .ata
            .drives
            .iter_mut()
            .zip(self.bus.ata.drives.iter_mut())
        {
            let saved = disks.next().flatten();
            let Some(d) = d else { continue };
            // A disk in a sparse image file stays where it is (its sectors
            // are in the file, not in the state).
            if let Some(o) = old.as_mut().filter(|o| o.kind == d.kind) {
                d.sparse = std::mem::take(&mut o.sparse);
            }
            if d.kind == ata::Kind::Disk {
                d.image = saved;
            }
        }
        new.bus.rom = std::mem::take(&mut self.bus.rom);
        *self = new;
        Ok(())
    }

    /// The whole machine (CPU, RAM, devices, disks, video RAM) as bytes:
    /// the machine, then the ATA disks' contents. A disk in a sparse image
    /// file is not copied (it is used in place).
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = STATE_MAGIC.to_vec();
        out.extend_from_slice(&rom_sum(&self.bus.rom).to_le_bytes());
        out.extend(postcard::to_stdvec(self).expect("state serializes"));
        let disks: Vec<Option<&Vec<u8>>> = self
            .bus
            .ata
            .drives
            .iter()
            .map(|d| {
                d.as_ref()
                    .filter(|d| d.kind == ata::Kind::Disk)
                    .and_then(|d| d.image.as_ref())
            })
            .collect();
        out.extend(postcard::to_stdvec(&disks).expect("state serializes"));
        out
    }

    /// The contents of the ATA disk at `unit` (0 master, 1 slave), when it
    /// is held in memory (not a sparse image file).
    pub fn ata_disk(&self, unit: usize) -> Option<&[u8]> {
        self.bus.ata.drives[unit & 1]
            .as_ref()
            .filter(|d| d.kind == ata::Kind::Disk)
            .and_then(|d| d.image.as_deref())
    }

    /// Attach a hard disk kept in a sparse image file to the ATA channel
    /// (used in place: nothing to write back).
    pub fn attach_ata_sparse_disk(&mut self, unit: usize, image: mac_core::sparse::SparseImage) {
        self.bus.ata.attach(unit, Drive::sparse_disk(image));
    }

    // ---- the calls the desktop frontend makes of every machine ------------

    /// Parameter RAM, which Cuda keeps (256 bytes in the classic order).
    pub fn pram(&self) -> &[u8; 256] {
        self.bus.cuda.pram[..256]
            .try_into()
            .expect("256 bytes of PRAM")
    }

    pub fn set_pram(&mut self, pram: &[u8; 256]) {
        self.bus.cuda.pram[..256].copy_from_slice(pram);
    }

    /// Start from the disk at SCSI `id`: the Startup Disk control panel's
    /// record in parameter RAM ($78).
    pub fn set_startup_scsi_id(&mut self, id: u8) {
        let r = mac_devices::rtc::startup_record_for_scsi(id);
        self.bus.cuda.pram[0x78..0x7C].copy_from_slice(&r);
    }

    pub fn set_clock_unix(&mut self, unix_secs: u64) {
        self.bus.cuda.seconds = (unix_secs + 2_082_844_800) as u32;
    }

    pub fn mouse_rearm(&mut self) {
        self.bus.cuda.adb.mouse_rearm();
    }

    pub fn fault(&self) -> Option<&'static str> {
        self.cpu
            .halted
            .then_some("the processor halted after a double bus or address error")
    }

    pub fn powered_off(&self) -> bool {
        self.bus.cuda.power_off
    }

    /// The screen's size as Valkyrie shows it (640x480 before the ROM sets
    /// a mode).
    pub fn screen_size(&self) -> (u32, u32) {
        match self.bus.video.size() {
            (0, _) | (_, 0) => (640, 480),
            s => s,
        }
    }

    /// The ROM boots on its own; nothing to pace.
    pub fn boot_pacing_done(&self) -> bool {
        true
    }

    /// The Finder is the running application (low memory CurApName, $910).
    pub fn finder_running(&mut self) -> bool {
        const NAME: &[u8; 6] = b"Finder";
        self.lm8(0x910) == 6 && (0..6).all(|i| self.lm8(0x911 + i) == NAME[i as usize])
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

    fn sm8(&mut self, a: u32, v: u8) {
        let p = self.tr(a);
        if let Some(b) = self.bus.ram.get_mut(p as usize) {
            *b = v;
        }
    }

    /// The program is about to call `_GetNextEvent` / `_WaitNextEvent`: the
    /// Toolbox is idle, so a trap can be run from outside.
    fn at_event_call(&mut self) -> bool {
        matches!(
            self.bus.read16(self.cpu.pc),
            0xA860 | 0xA970 | 0xA030 | 0xA031
        )
    }

    /// Execute `trap` from a two-word stub above the stack with an I/O
    /// parameter block whose `ioVRefNum` is `vref`, then return D0. The
    /// interrupted state is restored.
    fn run_trap(&mut self, trap: u16, vref: u16) -> i32 {
        self.run_trap_stub(trap, 0, 0, vref, true)
    }

    /// [`Self::run_trap`], or without `param` with A0 and D0 as given.
    fn run_trap_stub(&mut self, trap: u16, a0: u32, d0: u32, vref: u16, param: bool) -> i32 {
        const SENTINEL: u32 = 0x0000_01FE; // low memory, never executed
        let saved = (self.cpu.d, self.cpu.a, self.cpu.pc, self.cpu.sr());
        let base = self.cpu.a[7].wrapping_sub(96);
        for i in 0..96 {
            self.sm8(base + i, 0);
        }
        self.p32(base, SENTINEL);
        for (i, b) in [(trap >> 8) as u8, trap as u8, 0x4E, 0x75]
            .into_iter()
            .enumerate()
        {
            self.sm8(base + 88 + i as u32, b);
        }
        self.cpu.a[7] = base;
        if param {
            self.sm8(base + 4 + 22, (vref >> 8) as u8);
            self.sm8(base + 4 + 23, vref as u8);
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

    /// `_UnmountVol` and `_Eject` for `drive`, then the CD-ROM drive's tray.
    fn run_eject(&mut self, drive: u16) {
        for trap in [0xA00Eu16, 0xA017] {
            self.run_trap(trap, drive);
        }
        self.finish_cd_eject(drive);
    }

    /// What a read of `a` would return, for RAM, ROM and video memory only,
    /// without a read's side effects. A debugger's view.
    pub fn peek8(&self, a: u32) -> Option<u8> {
        match a >> 28 {
            0 if self.bus.overlay() && (a as usize) < self.bus.rom.len() => {
                Some(self.bus.rom[a as usize])
            }
            0 => Some(self.bus.ram.get(a as usize).copied().unwrap_or(0)),
            4 => Some(self.bus.rom[(a as usize) & (self.bus.rom.len() - 1)]),
            0xF if a >> 20 == 0xF90 => Some(self.bus.video.vram[(a & 0xF_FFFF) as usize]),
            _ => None,
        }
    }
}

impl Guest68k for Quadra630 {
    /// Through the 68040 MMU, as the OS sees memory.
    fn g8(&mut self, a: u32) -> u8 {
        self.lm8(a)
    }

    fn p8(&mut self, a: u32, v: u8) {
        self.sm8(a, v);
    }

    fn link(&self, p: u32) -> Option<u32> {
        (p != 0 && p < 0x4000_0000).then_some(p)
    }

    fn scsi(&self) -> &Ncr5380 {
        &self.bus.scsi
    }

    fn scsi_mut(&mut self) -> &mut Ncr5380 {
        &mut self.bus.scsi
    }

    /// No floppy drive is emulated (SWIM2): drive numbers no drive has.
    fn floppy_drives(&self) -> (u16, u16) {
        (0xFFFF, 0xFFFE)
    }

    fn floppy_bay(&mut self) -> FloppyBay<'_> {
        let [internal, external] = &mut self.floppy;
        FloppyBay {
            internal,
            external,
            ejected: &mut self.ejected,
            iwm: &mut self.iwm,
            swim: None,
        }
    }

    fn request_eject(&mut self, drive: u16) {
        self.pending_eject = Some(drive);
    }

    fn sony_block(&self) -> u32 {
        self.cpu.a[0]
    }

    fn sony_finish(&mut self, d0: u32) {
        self.cpu.d[0] = d0;
    }

    fn sony_moved(&mut self, _ext: bool, _write: bool, _blocks: u32) {}
}

impl Machine for Quadra630 {
    fn step_frame(&mut self) {
        self.frame_done = false;
        while !self.frame_done {
            self.step();
        }
    }

    fn framebuffer(&self) -> FrameBuffer<'_> {
        let base = valkyrie::FRAME_BASE;
        FrameBuffer {
            width: 640,
            height: 480,
            stride: 80,
            format: PixelFormat::Mono1,
            data: &self.bus.video.vram[base..base + 80 * 480],
        }
    }

    fn color_frame(&self) -> Option<ColorFrame<'_>> {
        self.bus.video.color_frame()
    }

    fn drain_audio(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.audio);
    }

    fn audio_sample_rate(&self) -> u32 {
        22_254
    }

    fn key_event(&mut self, adb_code: u8, down: bool) {
        self.bus.cuda.key_event(adb_code, down);
    }

    fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.bus.cuda.adb.mouse_move(i32::from(dx), i32::from(dy));
    }

    fn mouse_button(&mut self, down: bool) {
        self.bus.cuda.adb.mouse_button(down);
    }

    fn insert_floppy(&mut self, _drive: usize, _image: Vec<u8>) {}

    fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
        self.frame_pos = 0;
        self.dev_accum = 0;
        // The volumes are mounted again once the new Finder runs.
        if self.scsi_mount != 0 {
            self.scsi_mount = 4;
        }
    }
}

/// The board without Apple's ROM: a 1 MB ROM made here (reset vectors and a
/// few instructions) is enough for the memory map, the machine ID and the
/// processor's start. What the real ROM does on this board is in
/// `tests/boot_lc580.rs`.
#[cfg(test)]
mod tests {
    use super::*;

    /// Stack at $8000, start at $4000_0100 where `code` is; a marker in the
    /// last long word.
    fn rom(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10_0000];
        rom[0..4].copy_from_slice(&0x0000_8000u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x4000_0100u32.to_be_bytes());
        rom[0x100..0x100 + code.len()].copy_from_slice(code);
        rom[0xF_FFFC..].copy_from_slice(&0xCAFE_F00Du32.to_be_bytes());
        rom
    }

    #[test]
    fn the_rom_is_at_zero_until_it_is_read_at_its_own_address() {
        let mut b = Q630Bus::new(rom(&[]), 4 << 20, ID_LC_580);
        assert_eq!(b.read32(0), 0x8000, "the reset vectors come from the ROM");
        b.write32(0x10, 0x1234_5678);
        assert_eq!(b.read32(0x10), 0, "the ROM still shows over the RAM");
        assert_eq!(b.read32(0x400F_FFFC), 0xCAFE_F00D);
        assert_eq!(b.read32(0), 0, "RAM once the ROM was read at $4000_0000");
        assert_eq!(b.read32(0x10), 0x1234_5678, "written under the overlay");
        assert_eq!(b.read32(0x4010_0000), 0x8000, "the ROM repeats every 1 MB");
        // A reset puts the overlay back.
        b.reset();
        assert_eq!(b.read32(0), 0x8000);
    }

    #[test]
    fn the_machine_id_tells_the_lc_580_from_the_quadra_630() {
        for id in [ID_LC_580, ID_QUADRA_630] {
            let mut b = Q630Bus::new(rom(&[]), 4 << 20, id);
            assert_eq!(b.read32(0x5FFF_FFFC), id);
            assert_eq!(b.read8(0x5FFF_FFFF), id as u8);
        }
    }

    #[test]
    fn video_memory_is_at_f900_0000() {
        let mut b = Q630Bus::new(rom(&[]), 4 << 20, ID_LC_580);
        b.write8(VRAM_BASE + 0x10, 0x5A);
        b.write16(VRAM_BASE + 0x20, 0x1234);
        assert_eq!(b.read8(VRAM_BASE + 0x10), 0x5A);
        assert_eq!(b.video.vram[0x20..0x22], [0x12, 0x34]);
    }

    /// The processor starts from the ROM's vectors and runs its code: the
    /// machine ID goes into RAM and a word into video memory.
    #[test]
    fn the_processor_starts_at_the_rom_s_reset_vector() {
        let code: [u16; 10] = [
            0x2039, 0x5FFF, 0xFFFC, // MOVE.L $5FFF_FFFC,D0
            0x23C0, 0x0000, 0x2000, // MOVE.L D0,$2000
            0x33FC, 0x1234, 0xF900, 0x0000, // MOVE.W #$1234,$F900_0000
        ];
        let mut bytes: Vec<u8> = code.iter().flat_map(|w| w.to_be_bytes()).collect();
        bytes.extend_from_slice(&0x60FEu16.to_be_bytes()); // BRA.S *
        let mut m = Quadra630::new_lc580(rom(&bytes), 4 << 20);
        assert_eq!(m.cpu.pc, 0x4000_0100);
        for _ in 0..10 {
            m.step();
        }
        assert_eq!(m.cpu.pc, 0x4000_0114, "waiting in the loop");
        assert_eq!(m.bus.read32(0x2000), ID_LC_580);
        assert_eq!(m.bus.video.vram[0..2], [0x12, 0x34]);
    }
}
