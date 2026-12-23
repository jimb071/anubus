//! Memory interface the CPU runs against. Implementations apply their own
//! address masking (the Mac 68000 has a 24-bit bus) and big-endian assembly.

pub trait Bus {
    fn read8(&mut self, addr: u32) -> u8;
    fn read16(&mut self, addr: u32) -> u16;
    fn write8(&mut self, addr: u32, val: u8);
    fn write16(&mut self, addr: u32, val: u16);

    /// Returns (and clears) whether the access just performed hit unmapped
    /// space. The CPU polls this after each data/program access and raises a
    /// bus error exception if set. Buses that never fault can ignore it.
    /// The RESET instruction asserts the reset line: external devices go
    /// back to their power-on state (the processor itself is not affected).
    fn reset_devices(&mut self) {}

    fn take_bus_error(&mut self) -> bool {
        false
    }

    fn read32(&mut self, addr: u32) -> u32 {
        let hi = u32::from(self.read16(addr));
        let lo = u32::from(self.read16(addr.wrapping_add(2)));
        (hi << 16) | lo
    }

    fn write32(&mut self, addr: u32, val: u32) {
        self.write16(addr, (val >> 16) as u16);
        self.write16(addr.wrapping_add(2), val as u16);
    }
}
