//! A PCI USB card: one OHCI controller ([`Ohci`]) with two root-hub ports,
//! presented as the OPTi 82C861 ("FireLink") that most Mac USB cards of
//! 1999 were built on: vendor `1045`, device `C861`, class `0C0310` (USB,
//! OHCI), memory window 0 of 4 KB with the controller's registers, INTA#,
//! no expansion ROM. Mac OS 8.6 and later drive such a card with Apple's
//! own OHCI driver, and Open Firmware builds a node for it from its class.

use crate::ohci::Ohci;
use crate::pci::{PciCard, PciFunction};

pub const VENDOR: u16 = 0x1045;
pub const DEVICE: u16 = 0xC861;
pub const CLASS: u32 = 0x0C_0310;
pub const REVISION: u8 = 0x10;
/// The register window (base address register 0).
pub const WINDOW: u32 = 0x1000;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct UsbCard {
    cfg: PciFunction,
    /// The controller, with whatever is plugged into its ports.
    pub ohci: Ohci,
}

impl UsbCard {
    pub fn new() -> UsbCard {
        UsbCard {
            cfg: UsbCard::config_space(),
            ohci: Ohci::new(),
        }
    }

    fn config_space() -> PciFunction {
        let mut f = PciFunction::new(VENDOR, DEVICE, CLASS, REVISION);
        f.set_bar(0, WINDOW, 0);
        f.set_interrupt_pin(1);
        f
    }
}

impl Default for UsbCard {
    fn default() -> Self {
        UsbCard::new()
    }
}

impl PciCard for UsbCard {
    fn config(&self) -> &PciFunction {
        &self.cfg
    }

    fn config_mut(&mut self) -> &mut PciFunction {
        &mut self.cfg
    }

    fn read(&mut self, _bar: usize, off: u32) -> u32 {
        self.ohci.read(off)
    }

    fn write(&mut self, _bar: usize, off: u32, le: u32, mask: u32, _ram: &mut [u8]) {
        self.ohci.write_masked(off, le, mask);
    }

    fn advance(&mut self, cycles: u32, ram: &mut [u8]) {
        self.ohci.advance(cycles, ram);
    }

    fn irq(&self) -> bool {
        self.ohci.irq()
    }

    fn reset(&mut self) {
        self.cfg = UsbCard::config_space();
        self.ohci.power_on();
    }

    fn take_writes(&mut self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.ohci.wrote)
    }
}
