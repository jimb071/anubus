/// Generic big-endian physical bus used by devices and machine glue.
/// Address masking (e.g. 24-bit on 68000 Macs) is the implementer's job.
pub trait Bus {
    fn read8(&mut self, addr: u32) -> u8;
    fn write8(&mut self, addr: u32, val: u8);

    fn read16(&mut self, addr: u32) -> u16 {
        u16::from(self.read8(addr)) << 8 | u16::from(self.read8(addr.wrapping_add(1)))
    }

    fn write16(&mut self, addr: u32, val: u16) {
        self.write8(addr, (val >> 8) as u8);
        self.write8(addr.wrapping_add(1), val as u8);
    }

    fn read32(&mut self, addr: u32) -> u32 {
        u32::from(self.read16(addr)) << 16 | u32::from(self.read16(addr.wrapping_add(2)))
    }

    fn write32(&mut self, addr: u32, val: u32) {
        self.write16(addr, (val >> 16) as u16);
        self.write16(addr.wrapping_add(2), val as u16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem([u8; 8]);
    impl Bus for Mem {
        fn read8(&mut self, a: u32) -> u8 {
            self.0[a as usize]
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.0[a as usize] = v;
        }
    }

    #[test]
    fn big_endian_defaults() {
        let mut m = Mem([0; 8]);
        m.write32(0, 0x1234_5678);
        assert_eq!(m.0[..4], [0x12, 0x34, 0x56, 0x78]);
        assert_eq!(m.read16(2), 0x5678);
    }
}
