//! Effective-address decoding and operand access.

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception};
use crate::regs::Size;

/// A resolved operand location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ea {
    DataReg(u8),
    AddrReg(u8),
    Mem(u32),
    Imm(u32),
}

impl Cpu {
    /// Fetch one instruction-stream word at PC and advance.
    pub fn fetch16<B: Bus>(&mut self, bus: &mut B) -> Result<u16, Exception> {
        if self.pc & 1 != 0 {
            return Err(Exception::AddressError {
                addr: self.pc,
                write: false,
                program: true,
            });
        }
        let mut held = None;
        if self.prefetch[0].is_some() {
            let pc = self.pc;
            held = self
                .prefetch
                .iter()
                .flatten()
                .find(|&&(a, _)| a == pc)
                .map(|&(_, p)| p);
            if held.is_none() {
                // Execution left the words the pipeline held.
                self.prefetch = [None; 2];
            }
        }
        let pa = if let Some(pa) = held {
            pa
        } else if self.mmu.active {
            self.translate_access(bus, self.pc, false, true)?
        } else {
            self.pc
        };
        let w = bus.read16(pa);
        if bus.take_bus_error() {
            return Err(Exception::BusError {
                addr: self.pc,
                write: false,
                program: true,
            });
        }
        self.pc = self.pc.wrapping_add(2);
        Ok(w)
    }

    pub fn fetch32<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Exception> {
        let hi = u32::from(self.fetch16(bus)?);
        let lo = u32::from(self.fetch16(bus)?);
        Ok((hi << 16) | lo)
    }

    /// Decode the effective address `mode`/`reg`, consuming extension words
    /// and applying post-increment / pre-decrement side effects.
    fn decode_ea_inner<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        size: Size,
    ) -> Result<Ea, Exception> {
        let r = usize::from(reg);
        match mode {
            0 => Ok(Ea::DataReg(reg)),
            1 => Ok(Ea::AddrReg(reg)),
            2 => Ok(Ea::Mem(self.a[r])),
            3 => {
                let addr = self.a[r];
                let step = Self::step_bytes(reg, size);
                self.a[r] = addr.wrapping_add(step);
                self.postinc_undo = Some((reg, step, size == Size::Long));
                Ok(Ea::Mem(addr))
            }
            4 => {
                self.a[r] = self.a[r].wrapping_sub(Self::step_bytes(reg, size));
                Ok(Ea::Mem(self.a[r]))
            }
            5 => {
                let d = self.fetch16(bus)? as i16 as i32 as u32;
                Ok(Ea::Mem(self.a[r].wrapping_add(d)))
            }
            6 => {
                let base = self.a[r];
                Ok(Ea::Mem(self.indexed(bus, base)?))
            }
            7 => match reg {
                0 => Ok(Ea::Mem(self.fetch16(bus)? as i16 as i32 as u32)),
                1 => Ok(Ea::Mem(self.fetch32(bus)?)),
                2 => {
                    let base = self.pc; // address of the extension word
                    let d = self.fetch16(bus)? as i16 as i32 as u32;
                    Ok(Ea::Mem(base.wrapping_add(d)))
                }
                3 => {
                    let base = self.pc;
                    Ok(Ea::Mem(self.indexed(bus, base)?))
                }
                4 => {
                    let v = match size {
                        Size::Byte => u32::from(self.fetch16(bus)?) & 0xFF,
                        Size::Word => u32::from(self.fetch16(bus)?),
                        Size::Long => self.fetch32(bus)?,
                    };
                    Ok(Ea::Imm(v))
                }
                _ => Err(Exception::IllegalInstruction),
            },
            _ => Err(Exception::IllegalInstruction),
        }
    }

    /// Decode an effective address and record the address-error bookkeeping
    /// (stacked PC and elapsed time) that depends on the addressing mode.
    pub fn decode_ea<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        size: Size,
    ) -> Result<Ea, Exception> {
        let ea = self.decode_ea_inner(bus, mode, reg, size)?;
        self.acc += Self::ea_prep_time(mode, reg, size);
        self.ae_pc = self
            .start_pc
            .wrapping_add(Self::ea_ae_offset(mode, reg, size));
        self.ea_program = mode == 7 && matches!(reg, 2 | 3);
        Ok(ea)
    }

    /// Time spent calculating the address, excluding the data access itself.
    pub(crate) const fn ea_prep_time(mode: u8, reg: u8, size: Size) -> u32 {
        match mode {
            4 => 2,
            5 => 4,
            6 => 6,
            7 => match reg {
                0 | 2 => 4,
                1 => 8,
                3 => 6,
                _ => {
                    if matches!(size, Size::Long) {
                        8
                    } else {
                        4
                    }
                }
            },
            _ => 0,
        }
    }

    /// Offset from the opcode address of the PC stacked by an address error
    /// raised while accessing this operand.
    pub(crate) const fn ea_ae_offset(mode: u8, reg: u8, size: Size) -> u32 {
        match mode {
            4 => {
                if matches!(size, Size::Long) {
                    2
                } else {
                    4
                }
            }
            7 => match reg {
                0 | 4 => 4,
                1 => 6,
                _ => 2,
            },
            _ => 2,
        }
    }

    /// Increment/decrement amount; A7 stays word-aligned for byte accesses.
    const fn step_bytes(reg: u8, size: Size) -> u32 {
        if reg == 7 && matches!(size, Size::Byte) {
            2
        } else {
            size.bytes()
        }
    }

    /// Brief-format extension word: `base + Xn(.W/.L) + disp8`.
    fn indexed<B: Bus>(&mut self, bus: &mut B, base: u32) -> Result<u32, Exception> {
        let ext = self.fetch16(bus)?;
        if self.is_020() {
            return self.indexed_020(bus, base, ext);
        }
        let idx = usize::from((ext >> 12) & 7);
        let xn = if ext & 0x8000 != 0 {
            self.a[idx]
        } else {
            self.d[idx]
        };
        let xn = if ext & 0x0800 != 0 {
            xn
        } else {
            xn as u16 as i16 as i32 as u32
        };
        let disp = ext as u8 as i8 as i32 as u32;
        Ok(base.wrapping_add(xn).wrapping_add(disp))
    }

    /// A faulting access rolls back its own post-increment: always for
    /// writes, and for reads only when the access is a long word.
    fn undo_postinc(&mut self, write: bool) {
        if let Some((reg, step, long)) = self.postinc_undo.take() {
            if write || long {
                let r = usize::from(reg);
                self.a[r] = self.a[r].wrapping_sub(step);
            }
        }
    }

    pub fn read_mem<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        size: Size,
    ) -> Result<u32, Exception> {
        if self.is_020() {
            return self.read_mem_020(bus, addr, size);
        }
        if size != Size::Byte && addr & 1 != 0 {
            self.undo_postinc(false);
            return Err(Exception::AddressError {
                addr,
                write: false,
                program: self.ea_program,
            });
        }
        self.postinc_undo = None;
        self.acc += if size == Size::Long { 8 } else { 4 };
        let v = match size {
            Size::Byte => u32::from(bus.read8(addr)),
            Size::Word => u32::from(bus.read16(addr)),
            Size::Long => bus.read32(addr),
        };
        if bus.take_bus_error() {
            return Err(Exception::BusError {
                addr,
                write: false,
                program: self.ea_program,
            });
        }
        Ok(v)
    }

    pub fn write_mem<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        size: Size,
        val: u32,
    ) -> Result<(), Exception> {
        if self.is_020() {
            return self.write_mem_020(bus, addr, size, val);
        }
        if size != Size::Byte && addr & 1 != 0 {
            self.undo_postinc(true);
            return Err(Exception::AddressError {
                addr,
                write: true,
                program: self.ea_program,
            });
        }
        self.postinc_undo = None;
        self.acc += if size == Size::Long { 8 } else { 4 };
        match size {
            Size::Byte => bus.write8(addr, val as u8),
            Size::Word => bus.write16(addr, val as u16),
            Size::Long => bus.write32(addr, val),
        }
        if bus.take_bus_error() {
            return Err(Exception::BusError {
                addr,
                write: true,
                program: self.ea_program,
            });
        }
        Ok(())
    }

    pub fn read_ea<B: Bus>(&mut self, bus: &mut B, ea: Ea, size: Size) -> Result<u32, Exception> {
        match ea {
            Ea::DataReg(r) => Ok(self.d[usize::from(r)] & size.mask()),
            Ea::AddrReg(r) => Ok(self.a[usize::from(r)] & size.mask()),
            Ea::Mem(addr) => self.read_mem(bus, addr, size),
            Ea::Imm(v) => Ok(v & size.mask()),
        }
    }

    /// Write `val` (low `size` bits). Data-register writes preserve the
    /// untouched upper bits; address-register writes are sign-extended.
    pub fn write_ea<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: Ea,
        size: Size,
        val: u32,
    ) -> Result<(), Exception> {
        match ea {
            Ea::DataReg(r) => {
                let d = &mut self.d[usize::from(r)];
                *d = (*d & !size.mask()) | (val & size.mask());
                Ok(())
            }
            Ea::AddrReg(r) => {
                self.a[usize::from(r)] = size.sign_extend(val & size.mask());
                Ok(())
            }
            Ea::Mem(addr) => self.write_mem(bus, addr, size, val),
            Ea::Imm(_) => Err(Exception::IllegalInstruction),
        }
    }
}
