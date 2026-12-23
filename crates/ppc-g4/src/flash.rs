//! The NVRAM part of the boot ROM's flash: Open Firmware's `/nvram@fff04000`
//! (`nvram,flash`, 16 KB at `0xFFF0_4000` as two 8 KB blocks, the second at
//! `0xFFF0_6000`). Open Firmware 4.2.8f1 uses the Intel/Sharp command set
//! (seen when `reset-all` commits a `setenv`): `0x20` then `0xD0` at an
//! address erases its 8 KB block, `0x40` (or `0x10`) then a data byte
//! programs one byte (bits can only go from 1 to 0), `0x70` reads the
//! status register, `0x50` clears it, `0x90` reads the identifier, `0xFF`
//! returns to reading the array. After an erase or a program, reads return
//! the status (`0x80`: ready, no error) until `0xFF`. Writes elsewhere in
//! the ROM are ignored.

/// Where the NVRAM blocks are, as offsets in the 1 MB ROM.
pub const NVRAM_OFFSET: usize = 0x4000;
pub const NVRAM_SIZE: usize = 0x4000;
pub const BLOCK_SIZE: usize = 0x2000;

/// Status register: ready, no error.
pub const STATUS_READY: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum Mode {
    #[default]
    Array,
    Status,
    Id,
    /// `0x20` was written; `0xD0` confirms the erase.
    EraseSetup,
    /// `0x40`/`0x10` was written; the next write is the data.
    Program,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Flash {
    mode: Mode,
    /// Commands carried out: (erases, bytes programmed).
    pub erases: u32,
    pub programs: u32,
    /// A program or erase changed the contents since the last call to
    /// [`Flash::take_dirty`] (the image should be saved).
    dirty: bool,
}

impl Flash {
    pub fn new() -> Flash {
        Flash::default()
    }

    /// Whether ROM offset `o` belongs to the NVRAM blocks.
    pub fn covers(o: usize) -> bool {
        (NVRAM_OFFSET..NVRAM_OFFSET + NVRAM_SIZE).contains(&o)
    }

    /// A byte read at ROM offset `o` (in the NVRAM blocks).
    pub fn read(&self, rom: &[u8], o: usize) -> u8 {
        match self.mode {
            Mode::Array => rom[o],
            Mode::Id => match o & 1 {
                // Sharp, LH28F800-family identifier (not checked by the
                // firmware as far as seen).
                0 => 0xB0,
                _ => 0x4B,
            },
            _ => STATUS_READY,
        }
    }

    /// A byte written at ROM offset `o` (in the NVRAM blocks).
    pub fn write(&mut self, rom: &mut [u8], o: usize, v: u8) {
        match self.mode {
            Mode::EraseSetup => {
                if v == 0xD0 {
                    let start = o & !(BLOCK_SIZE - 1);
                    rom[start..start + BLOCK_SIZE].fill(0xFF);
                    self.erases += 1;
                    self.dirty = true;
                }
                self.mode = Mode::Status;
            }
            Mode::Program => {
                rom[o] &= v;
                self.programs += 1;
                self.dirty = true;
                self.mode = Mode::Status;
            }
            _ => {
                self.mode = match v {
                    0xFF => Mode::Array,
                    0x70 | 0x50 => Mode::Status,
                    0x90 => Mode::Id,
                    0x20 => Mode::EraseSetup,
                    0x40 | 0x10 => Mode::Program,
                    _ => self.mode,
                }
            }
        }
    }

    /// Whether the contents changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erase_program_and_read_back_like_open_firmware() {
        let mut rom = vec![0u8; 0x10_0000];
        let mut f = Flash::new();
        let o = 0x6000;
        // Erase the second block: reads give the status until 0xFF.
        f.write(&mut rom, o, 0x20);
        f.write(&mut rom, o, 0xD0);
        assert_eq!(f.read(&rom, o), STATUS_READY);
        f.write(&mut rom, o, 0xFF);
        assert!(rom[0x6000..0x8000].iter().all(|&b| b == 0xFF));
        assert_eq!(rom[0x5FFF], 0, "the first block is untouched");
        // Program two bytes, polling the status in between.
        f.write(&mut rom, o, 0x40);
        f.write(&mut rom, o, 0x5A);
        assert_eq!(f.read(&rom, o + 1), STATUS_READY);
        f.write(&mut rom, o + 1, 0x40);
        f.write(&mut rom, o + 1, 0x82);
        f.write(&mut rom, o, 0xFF);
        assert_eq!([f.read(&rom, o), f.read(&rom, o + 1)], [0x5A, 0x82]);
        // Programming only clears bits.
        f.write(&mut rom, o, 0x40);
        f.write(&mut rom, o, 0xFF);
        f.write(&mut rom, o, 0xFF);
        assert_eq!(rom[o], 0x5A);
        assert_eq!((f.erases, f.programs), (1, 3));
        assert!(f.take_dirty());
        assert!(!f.take_dirty());
    }
}
