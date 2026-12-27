//! The machine: the processor with its bus, its ROM, reset, the cards in
//! its slots, the run loop that keeps the devices and the interrupt line
//! up to date, the floppy drive, NVRAM and the processor's rate.

use crate::pci::Card;
use crate::{dbdma, fdc, nvram, nvram_chrp, pci_slots, yosemite, Board, G3Bus};
use crate::{FLOPPY_UNIT, REAL_MIPS, ROM_BASE, ROM_SIZE};
use ppc_core::Cpu;

/// The whole machine.
pub struct BeigeG3 {
    pub cpu: Cpu,
    pub bus: G3Bus,
    /// Resets taken (Cuda's RESET_SYSTEM).
    pub resets: u32,
    /// The network behind the Ethernet port: a user-mode NAT to the host's
    /// network (`None`: no cable). Frames move once per video frame.
    pub nat: Option<mac_devices::slirp::Nat>,
    nat_frame: u64,
    /// The processor's instruction cache is used (default; switched off it
    /// fetches every instruction through translation and the bus, which is
    /// slower and only useful to rule the cache out).
    pub icache: bool,
    /// Pages of the instruction cache (see `ppc_core::DEFAULT_CODE_PAGES`):
    /// `PPC_JIT_PAGES` from the environment, else the default. Change it
    /// with `set_code_pages`.
    code_pages: usize,
}

impl BeigeG3 {
    /// A machine with `ram_mb` of RAM and no ROM (load one with [`load_rom`]).
    ///
    /// [`load_rom`]: BeigeG3::load_rom
    pub fn new(ram_mb: usize) -> BeigeG3 {
        BeigeG3::for_board(Board::Gossamer, ram_mb)
    }

    /// A Blue and White G3 ("Yosemite") with `ram_mb` of RAM and no ROM.
    pub fn blue_and_white(ram_mb: usize) -> BeigeG3 {
        BeigeG3::for_board(Board::Yosemite, ram_mb)
    }

    /// A Power Mac G4 (PCI Graphics, "Yikes!", `PowerMac1,2`) with
    /// `ram_mb` of RAM and no ROM: the Blue and White G3's board with a
    /// 7400 (AltiVec). Give it its ROM with [`BeigeG3::load_g4_rom`].
    pub fn power_mac_g4_pci(ram_mb: usize) -> BeigeG3 {
        let mut m = BeigeG3::for_board(Board::Yosemite, ram_mb);
        m.cpu.model = ppc_core::CpuModel::Ppc7400;
        m
    }

    /// The processor is a 7400: the Power Mac G4 (PCI Graphics).
    pub fn is_g4(&self) -> bool {
        self.cpu.model == ppc_core::CpuModel::Ppc7400
    }

    /// Install a boot ROM for the Power Mac G4 (PCI Graphics). No boot
    /// ROM of that machine is known here; the Blue and White G3's (build
    /// 1.1f4) runs the board with two accommodations. Its Open Firmware
    /// refuses any processor but the 750, so the test is widened in the
    /// installed copy (`mac_core::fw_update::lift_g4_block`); and it
    /// calls the machine `PowerMac1,1`, so [`BeigeG3::name_as_g4`] has
    /// `nvramrc` rename it. An image without that test (a real G4 ROM) is
    /// installed as it is, and NVRAM is left alone.
    pub fn load_g4_rom(&mut self, image: &[u8]) -> bool {
        let mut image = image.to_vec();
        let lifted = mac_core::fw_update::lift_g4_block(&mut image);
        self.load_rom(&image) && (!lifted || self.name_as_g4())
    }

    /// Put [`yosemite::G4_NVRAMRC`] in NVRAM's `nvramrc` with
    /// `use-nvramrc?` true, keeping the script's other lines: Open
    /// Firmware then names the machine `PowerMac1,2`. Call it again after
    /// NVRAM is replaced or cleared. False when it does not fit.
    pub fn name_as_g4(&mut self) -> bool {
        let vars = nvram_chrp::variables(&self.bus.nvram);
        let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let script = get("nvramrc").unwrap_or_default();
        let mut lines: Vec<&str> = script
            .split(['\n', '\r'])
            .filter(|l| !l.trim().is_empty())
            // (One an earlier version put there gives way.)
            .filter(|l| !l.trim().starts_with(yosemite::G4_NVRAMRC_START))
            .collect();
        lines.insert(0, yosemite::G4_NVRAMRC);
        let script = lines.join("\n");
        nvram_chrp::set_variables(
            &mut self.bus.nvram,
            &[("use-nvramrc?", "true"), ("nvramrc", &script)],
        )
    }

    /// The machine of `board`.
    pub fn for_board(board: Board, ram_mb: usize) -> BeigeG3 {
        let mut cpu = Cpu::new();
        // Firmware delay loops spin on the time base; at the real ratio (16
        // instructions per tick) they take too long to interpret. The Blue
        // and White G3's firmware and systems measure the time base, and
        // need it within bounds ([`yosemite::TIME_BASE_MHZ`]): 19
        // instructions a tick at the 266 MIPS a new machine runs at.
        cpu.tb_div = match board {
            Board::Gossamer => 2,
            Board::Yosemite => REAL_MIPS / yosemite::TIME_BASE_MHZ,
        };
        // The Mac OS on the Blue and White G3 calibrates the 750's thermal
        // assist unit at start-up (it polls THRM1 for TIV with interrupts
        // off); on the Beige G3 it never touches it.
        cpu.thermal_750 = board == Board::Yosemite;
        BeigeG3 {
            cpu,
            bus: G3Bus::for_board(board, ram_mb),
            resets: 0,
            nat: None,
            nat_frame: 0,
            icache: true,
            code_pages: ppc_core::code_pages(ppc_core::DEFAULT_CODE_PAGES),
        }
    }

    /// Install a boot ROM image: 4 MB, or smaller (it then sits at the top of
    /// the 4 MB window, as a mirrored part would).
    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        if image.is_empty() || image.len() > ROM_SIZE {
            return false;
        }
        self.bus.rom = vec![0xFF; ROM_SIZE];
        let at = ROM_SIZE - image.len();
        self.bus.rom[at..].copy_from_slice(image);
        self.code_memory();
        true
    }

    /// A hardware reset: the processor at its reset vector, the ATA drives
    /// and DBDMA channels reset. Memory, PRAM and NVRAM keep their contents.
    pub fn reset(&mut self) {
        let (tb_div, model) = (self.cpu.tb_div, self.cpu.model);
        self.cpu = Cpu::new();
        self.cpu.tb_div = tb_div;
        // (The processor fitted stays: a 750, or the G4's 7400.)
        self.cpu.model = model;
        self.cpu.thermal_750 = self.bus.board == Board::Yosemite;
        self.resets += 1;
        for cell in 0..2 {
            self.bus.ata[cell].reset();
            self.bus.ata_dma[cell] = dbdma::Channel::new();
            self.bus.ata_dma_line[cell] = 0;
            self.bus.ata_busy[cell] = 0;
            self.bus.ata_line[cell] = false;
            self.bus.sound_dma[cell] = dbdma::Channel::new();
            self.bus.sound_dma_line[cell] = 0;
        }
        self.bus.scc_dma = std::array::from_fn(|_| dbdma::Channel::new());
        self.bus.fdc_dma = dbdma::Channel::new();
        self.bus.fdc_dma_line = 0;
        self.bus.bmac_dma = std::array::from_fn(|_| dbdma::Channel::new());
        self.bus.bmac_dma_line = [0; 2];
        self.bus.scc_dma_line = [0; 4];
        self.bus.slots.reset();
        self.bus.slot_window = None;
    }

    /// Put `card` in the PCI slot named `slot` (`A1`, `B1` or `C1`; see
    /// [`PCI_SLOTS`](crate::PCI_SLOTS)); false for a name that is not one.
    /// A power-on choice: call before the machine runs.
    pub fn insert_pci_card(&mut self, slot: &str, card: Card) -> bool {
        let Some(info) = pci_slots(self.bus.board).iter().find(|s| s.name == slot) else {
            return false;
        };
        self.bus.slot_window = None;
        self.bus.slots.insert(*info, card);
        true
    }

    /// [`BeigeG3::insert_pci_card`] with `rom` behind the card's
    /// expansion ROM register (Open Firmware runs its FCode when it
    /// probes the slot).
    pub fn insert_pci_card_with_rom(
        &mut self,
        slot: &str,
        card: Card,
        rom: Option<Vec<u8>>,
    ) -> bool {
        let Some(info) = pci_slots(self.bus.board).iter().find(|s| s.name == slot) else {
            return false;
        };
        self.bus.slot_window = None;
        self.bus.slots.insert_with_rom(*info, card, rom);
        true
    }

    /// The card in the PCI slot named `slot`.
    pub fn pci_card(&mut self, slot: &str) -> Option<&mut Card> {
        let info = pci_slots(self.bus.board).iter().find(|s| s.name == slot)?;
        self.bus.slots.card(info.dev)
    }

    /// Move the sound played since the last call to `out`: 44,100 Hz,
    /// 16-bit, interleaved left and right
    /// ([`screamer::HOST_RATE`](crate::screamer::HOST_RATE)).
    pub fn drain_audio(&mut self, out: &mut Vec<i16>) {
        self.bus.screamer.drain(out);
    }

    /// The 8 KB of Open Firmware NVRAM and the 256 bytes of PRAM, to keep
    /// between sessions (`setenv`, the Startup Disk choice, control panel
    /// settings).
    pub fn nvram_image(&self) -> Vec<u8> {
        [self.bus.nvram.as_slice(), self.bus.cuda.pram.as_slice()].concat()
    }

    /// Restore what [`BeigeG3::nvram_image`] saved; false for another size.
    pub fn load_nvram_image(&mut self, image: &[u8]) -> bool {
        let n = self.bus.nvram.len();
        if image.len() != n + self.bus.cuda.pram.len() {
            return false;
        }
        self.bus.nvram.copy_from_slice(&image[..n]);
        self.bus.cuda.pram.copy_from_slice(&image[n..]);
        true
    }

    /// The instructions run before the devices are next brought up to
    /// date: 15 device cycles' worth or so while a device is in a timed
    /// exchange ([`G3Bus::timing_busy`]), 80 otherwise (see
    /// [`BeigeG3::run`]).
    pub fn slice(&self) -> u64 {
        let mips = u64::from(self.bus.effective_mips());
        if self.bus.timing_busy() {
            mips.clamp(32, 256) * 2
        } else {
            (mips * 10).clamp(64, 4096)
        }
    }

    /// Run `n` instructions, keeping the devices and the interrupt line
    /// up to date every [`BeigeG3::slice`] instructions.
    pub fn run(&mut self, n: u64) {
        if self.icache != self.cpu.code_memory_set() {
            // A new, reset or restored processor, or the switch moved.
            self.code_memory();
        }
        self.bus.slot_window = None;
        let mut left = n;
        while left > 0 && !self.powered_off() {
            // The devices are brought up to date every 15 device cycles or
            // so (2 microseconds of guest time) while one of them is in a
            // timed exchange: Cuda's byte timing (40 cycles a byte) and
            // the interrupt pulses need that. The rest of the time it is
            // every 80 cycles (10 microseconds; 1,000 instructions at 100
            // MIPS against 200): each update ends a run of compiled code.
            // The choice is made from the devices' saved state alone, so
            // a machine resumed from a state takes the same steps. An
            // interrupt a device raises is seen at the next update, up to
            // 10 microseconds late; one the code has just acknowledged is
            // not taken again (`Bus::external_interrupt`).
            let chunk = left.min(self.slice());
            if self.cpu.use_jit {
                // The JIT runs the chunk; RAM that DMA wrote meanwhile is
                // handed to the instruction cache after it (the Mac OS runs
                // what a transfer brought in after its interrupt, which
                // comes between chunks).
                self.cpu.run(&mut self.bus, chunk);
            } else {
                for _ in 0..chunk {
                    self.cpu.step(&mut self.bus);
                    if self.bus.dma_maybe {
                        self.collect_dma_writes();
                    }
                }
            }
            self.bus.advance(chunk as u32);
            if self.bus.dma_maybe {
                self.collect_dma_writes();
            }
            if self.nat.is_some() && self.bus.frames != self.nat_frame {
                self.nat_frame = self.bus.frames;
                self.pump_network();
            }
            self.cpu.ext_irq = self.bus.irq_pending();
            if std::mem::take(&mut self.bus.cuda.reset_requested) {
                // Cuda pulls the reset line: the processor starts over at
                // the reset vector; RAM, PRAM and NVRAM keep their contents.
                self.reset();
            }
            left -= chunk;
        }
    }

    /// Frames from the guest to the NAT and the NAT's frames to the guest.
    pub fn pump_network(&mut self) {
        let Some(nat) = self.nat.as_mut() else {
            return;
        };
        for f in self.bus.enet_take_sent() {
            nat.send(&f);
        }
        for f in nat.poll() {
            self.bus.enet_receive(&f);
        }
    }

    /// Hand the RAM the DBDMA channels wrote to the processor's
    /// instruction cache.
    fn collect_dma_writes(&mut self) {
        self.bus.dma_maybe = false;
        let b = &mut self.bus;
        let channels = b
            .ata_dma
            .iter_mut()
            .chain(b.sound_dma.iter_mut())
            .chain(b.scc_dma.iter_mut())
            .chain([&mut b.mesh_dma, &mut b.fdc_dma])
            .chain(b.bmac_dma.iter_mut());
        for ch in channels {
            for (lo, hi) in ch.wrote.drain(..) {
                self.cpu.invalidate_code(lo, hi - lo);
            }
        }
        for (lo, hi) in b.slots.take_writes() {
            self.cpu.invalidate_code(lo, hi - lo);
        }
    }

    /// Give the instruction cache `pages` pages (clamped; the environment's
    /// `PPC_JIT_PAGES` wins over it). The cache is declared again at once,
    /// dropping what was cached and compiled, so it is meant for before the
    /// start or with a reset.
    pub fn set_code_pages(&mut self, pages: usize) {
        let pages = ppc_core::code_pages(pages);
        if pages != self.code_pages {
            self.code_pages = pages;
            if self.cpu.code_memory_set() {
                self.code_memory();
            }
        }
    }

    /// The pages the instruction cache is given (before the cap of RAM).
    pub fn code_pages(&self) -> usize {
        self.code_pages
    }

    /// Declare RAM and the ROM to the processor's instruction cache.
    fn code_memory(&mut self) {
        if self.icache {
            let ram = self.bus.ram.len() as u32;
            let rom = self.bus.rom.len() as u32;
            self.cpu
                .set_code_memory_pages(ram, ROM_BASE, rom, self.code_pages);
        } else {
            self.cpu.set_code_memory(0, 0, 0);
        }
    }

    /// Put a floppy disk image (1.44 MB or 720 KB, raw) in the drive. An
    /// image of another size (an 800 KB GCR disk) is refused: the
    /// controller reads MFM only.
    pub fn insert_floppy(&mut self, image: Vec<u8>, write_protected: bool) -> bool {
        match fdc::Disk::new(image, write_protected) {
            Some(disk) => {
                self.bus.fdc.insert(FLOPPY_UNIT, disk);
                true
            }
            None => false,
        }
    }

    /// Take the floppy out of the drive (a manual eject: the Mac OS notices
    /// the empty drive when its driver next looks).
    pub fn eject_floppy(&mut self) -> Option<fdc::Disk> {
        self.bus.fdc.eject(FLOPPY_UNIT)
    }

    /// The floppy in the drive.
    pub fn floppy(&self) -> Option<&fdc::Disk> {
        self.bus.fdc.drives[FLOPPY_UNIT].as_ref()
    }

    /// The Mac OS has switched the machine off (Cuda POWERDOWN, the end of
    /// Special > Shut Down): the processor no longer runs. A real Beige G3
    /// loses power here; carrying on runs into the code after the request,
    /// which ends in a system error.
    pub fn powered_off(&self) -> bool {
        self.bus.cuda.power_off
    }

    /// Set Open Firmware variables in NVRAM as `setenv` would (see
    /// [`nvram::OfConfig`]); the others keep their stored values, or the
    /// firmware defaults when NVRAM holds no valid block. Returns false if a
    /// name or value is not accepted (nothing is written then).
    pub fn set_of_variables(&mut self, vars: &[(&str, &str)]) -> bool {
        if self.bus.board == Board::Yosemite {
            // New World Open Firmware: CHRP partitions.
            return nvram_chrp::set_variables(&mut self.bus.nvram, vars);
        }
        let mut c = nvram::OfConfig::read(&self.bus.nvram).unwrap_or_default();
        vars.iter().all(|(k, v)| c.set(k, v)) && c.write(&mut self.bus.nvram)
    }

    /// The Open Firmware variables stored in NVRAM, if the block is valid.
    pub fn of_variables(&self) -> Option<nvram::OfConfig> {
        nvram::OfConfig::read(&self.bus.nvram)
    }

    /// Run the processor at `mips` million instructions a guest second,
    /// rounded down to a multiple of the board's time base rate
    /// ([`Board::time_base_mhz`]) and no slower than the board's fewest
    /// instructions a tick allow ([`Board::time_base_div_min`]: 50 MIPS on
    /// the Beige G3, 126 on the Blue and White G3), with the time base
    /// kept at that rate of guest time (on the Beige G3 two instructions a
    /// tick at 100), so the rate can change while the Mac OS runs without
    /// its clock or timers drifting. Returns the rate set.
    pub fn set_mips(&mut self, mips: u32) -> u32 {
        let rate = self.bus.board.time_base_mhz();
        let div = (mips / rate).max(self.bus.board.time_base_div_min());
        self.bus.mips = div * rate;
        self.cpu.tb_div = div;
        self.bus.mips
    }

    /// Run until the next vertical blank: one 60 Hz video frame, which is
    /// `mips` / 60 million instructions (about 4.4 million at 266).
    pub fn step_frame(&mut self) {
        let frame = self.bus.frames;
        let mut budget = u64::from(self.bus.mips.max(REAL_MIPS)) * 20_000;
        while self.bus.frames == frame && budget > 0 && !self.powered_off() {
            self.run(4_096);
            budget = budget.saturating_sub(4_096);
        }
    }
}
