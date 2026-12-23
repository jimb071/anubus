//! Operand sizes, status-register bits and condition-code evaluation.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Byte,
    Word,
    Long,
}

impl Size {
    pub const fn bytes(self) -> u32 {
        match self {
            Size::Byte => 1,
            Size::Word => 2,
            Size::Long => 4,
        }
    }

    pub const fn mask(self) -> u32 {
        match self {
            Size::Byte => 0xFF,
            Size::Word => 0xFFFF,
            Size::Long => 0xFFFF_FFFF,
        }
    }

    pub const fn msb(self) -> u32 {
        match self {
            Size::Byte => 0x80,
            Size::Word => 0x8000,
            Size::Long => 0x8000_0000,
        }
    }

    /// Standard two-bit size field (00 byte, 01 word, 10 long).
    pub const fn from_bits(bits: u16) -> Option<Size> {
        match bits {
            0 => Some(Size::Byte),
            1 => Some(Size::Word),
            2 => Some(Size::Long),
            _ => None,
        }
    }

    /// Sign-extend `v` (already masked to this size) to 32 bits.
    pub const fn sign_extend(self, v: u32) -> u32 {
        match self {
            Size::Byte => v as u8 as i8 as i32 as u32,
            Size::Word => v as u16 as i16 as i32 as u32,
            Size::Long => v,
        }
    }
}

pub const C: u16 = 0x0001;
pub const V: u16 = 0x0002;
pub const Z: u16 = 0x0004;
pub const N: u16 = 0x0008;
pub const X: u16 = 0x0010;
pub const CCR_MASK: u16 = 0x001F;
pub const INT_MASK: u16 = 0x0700;
pub const S: u16 = 0x2000;
pub const T: u16 = 0x8000;
/// Master/interrupt stack select (68020 and up).
pub const M: u16 = 0x1000;
/// Bits that exist in the 68000 SR.
pub const SR_VALID: u16 = T | S | INT_MASK | CCR_MASK;
/// Bits that exist in the 68020/030 SR (the M bit is added).
pub const SR_VALID_020: u16 = SR_VALID | M;

/// Evaluate a 4-bit condition code against `sr`.
pub const fn condition(cc: u8, sr: u16) -> bool {
    let c = sr & C != 0;
    let v = sr & V != 0;
    let z = sr & Z != 0;
    let n = sr & N != 0;
    match cc & 0xF {
        0x0 => true,
        0x1 => false,
        0x2 => !c && !z,
        0x3 => c || z,
        0x4 => !c,
        0x5 => c,
        0x6 => !z,
        0x7 => z,
        0x8 => !v,
        0x9 => v,
        0xA => !n,
        0xB => n,
        0xC => n == v,
        0xD => n != v,
        0xE => !z && n == v,
        _ => z || n != v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_extension() {
        assert_eq!(Size::Byte.sign_extend(0x80), 0xFFFF_FF80);
        assert_eq!(Size::Word.sign_extend(0x7FFF), 0x7FFF);
        assert_eq!(Size::Word.sign_extend(0x8000), 0xFFFF_8000);
    }

    #[test]
    fn conditions() {
        assert!(condition(0x7, Z)); // EQ
        assert!(!condition(0x6, Z)); // NE
        assert!(condition(0xC, N | V)); // GE
        assert!(condition(0xD, N)); // LT
        assert!(condition(0xE, 0)); // GT
        assert!(condition(0xF, Z)); // LE
        assert!(condition(0x2, 0)); // HI
        assert!(condition(0x3, C)); // LS
    }

    #[test]
    fn size_bits() {
        assert_eq!(Size::from_bits(2), Some(Size::Long));
        assert_eq!(Size::from_bits(3), None);
    }
}
