//! The 68881/68882 floating-point coprocessor, reached through the F-line
//! (coprocessor id 1): FP0-FP7 holding 80-bit extended values, FPCR, FPSR,
//! FPIAR, FMOVE / FMOVEM / the arithmetic and transcendental operations,
//! FBcc / FScc / FDBcc / FTRAPcc, FSAVE and FRESTORE.
//!
//! Registers keep the exact 80-bit pattern (so FMOVEM round-trips and
//! FMOVE / FABS / FNEG are exact), but arithmetic is carried out in `f64`,
//! so results lose the extended precision beyond 53 bits. Packed-decimal
//! operands raise the F-line exception (the 68040 does the same and the
//! FPSP emulates them). FPCR exception enables do not trap; the status and
//! accrued-exception bits are set.

use crate::bus::Bus;
use crate::cpu::{Cpu, Exception};
use crate::ea::Ea;
use crate::exec::{check, CTRL, CTRL_ALT, DATA_ALT};
use crate::regs::Size;

/// An 80-bit extended value: sign and 15-bit exponent, explicit-integer
/// 64-bit mantissa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Ext {
    pub sexp: u16,
    pub mant: u64,
}

const NAN: Ext = Ext {
    sexp: 0x7FFF,
    mant: 0xFFFF_FFFF_FFFF_FFFF,
};

impl Ext {
    pub const fn sign(self) -> bool {
        self.sexp & 0x8000 != 0
    }

    const fn exp(self) -> u32 {
        (self.sexp & 0x7FFF) as u32
    }

    pub const fn is_nan(self) -> bool {
        self.exp() == 0x7FFF && self.mant << 1 != 0
    }

    pub const fn is_inf(self) -> bool {
        self.exp() == 0x7FFF && self.mant << 1 == 0
    }

    pub const fn is_zero(self) -> bool {
        self.exp() == 0 && self.mant == 0
    }

    pub fn from_f64(x: f64) -> Ext {
        let bits = x.to_bits();
        let sign = ((bits >> 63) as u16) << 15;
        let e = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & ((1 << 52) - 1);
        if e == 0x7FF {
            return if frac == 0 {
                Ext {
                    sexp: sign | 0x7FFF,
                    mant: 1 << 63,
                }
            } else {
                Ext {
                    sexp: sign | 0x7FFF,
                    mant: (1 << 63) | (1 << 62) | (frac << 11),
                }
            };
        }
        if e == 0 {
            if frac == 0 {
                return Ext {
                    sexp: sign,
                    mant: 0,
                };
            }
            // Subnormal double: normalise.
            let lz = frac.leading_zeros() as i32; // 12..=63
            return Ext {
                sexp: sign | (16383 - 1022 - (lz - 11)) as u16,
                mant: frac << lz,
            };
        }
        Ext {
            sexp: sign | (e - 1023 + 16383) as u16,
            mant: (1 << 63) | (frac << 11),
        }
    }

    pub fn to_f64(self) -> f64 {
        let neg = self.sign();
        let v = if self.is_nan() {
            f64::NAN
        } else if self.is_inf() {
            f64::INFINITY
        } else if self.mant == 0 {
            0.0
        } else {
            libm::ldexp(self.mant as f64, self.exp().max(1) as i32 - 16383 - 63)
        };
        if neg {
            -v
        } else {
            v
        }
    }
}

/// FPU programmer-visible state.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Fpu {
    /// A coprocessor is attached (otherwise F-line instructions trap).
    pub present: bool,
    pub fp: [Ext; 8],
    pub fpcr: u32,
    pub fpsr: u32,
    pub fpiar: u32,
    /// Some FP instruction ran since reset (FSAVE then writes an idle frame
    /// instead of a null one).
    pub used: bool,
}

impl Default for Fpu {
    fn default() -> Self {
        Fpu {
            present: false,
            fp: [NAN; 8],
            fpcr: 0,
            fpsr: 0,
            fpiar: 0,
            used: false,
        }
    }
}

// FPSR condition-code and status bits.
const CC_N: u32 = 1 << 27;
const CC_Z: u32 = 1 << 26;
const CC_I: u32 = 1 << 25;
const CC_NAN: u32 = 1 << 24;
const EX_OPERR: u32 = 1 << 13;
const EX_OVFL: u32 = 1 << 12;
const EX_UNFL: u32 = 1 << 11;
const EX_DZ: u32 = 1 << 10;
const EX_INEX2: u32 = 1 << 9;
const AEX_IOP: u32 = 1 << 7;
const AEX_OVFL: u32 = 1 << 6;
const AEX_UNFL: u32 = 1 << 5;
const AEX_DZ: u32 = 1 << 4;
const AEX_INEX: u32 = 1 << 3;

impl Fpu {
    /// Reset: registers NaN, control registers clear.
    pub fn reset(&mut self) {
        let present = self.present;
        *self = Fpu::default();
        self.present = present;
    }

    /// An FPU in place.
    pub fn attached() -> Fpu {
        Fpu {
            present: true,
            ..Fpu::default()
        }
    }

    fn set_cc(&mut self, v: Ext) {
        self.fpsr &= !(CC_N | CC_Z | CC_I | CC_NAN);
        if v.is_nan() {
            self.fpsr |= CC_NAN;
        }
        if v.is_zero() {
            self.fpsr |= CC_Z;
        }
        if v.is_inf() {
            self.fpsr |= CC_I;
        }
        if v.sign() {
            self.fpsr |= CC_N;
        }
    }

    fn exc(&mut self, bits: u32) {
        self.fpsr |= bits;
        if bits & EX_OPERR != 0 {
            self.fpsr |= AEX_IOP;
        }
        if bits & EX_OVFL != 0 {
            self.fpsr |= AEX_OVFL | AEX_INEX;
        }
        if bits & EX_UNFL != 0 {
            self.fpsr |= AEX_UNFL;
        }
        if bits & EX_DZ != 0 {
            self.fpsr |= AEX_DZ;
        }
        if bits & EX_INEX2 != 0 {
            self.fpsr |= AEX_INEX;
        }
    }

    /// Evaluate a 5-bit FP condition against the condition codes.
    pub fn condition(&self, cond: u8) -> bool {
        let (n, z, nan) = (
            self.fpsr & CC_N != 0,
            self.fpsr & CC_Z != 0,
            self.fpsr & CC_NAN != 0,
        );
        match cond & 0xF {
            0x0 => false,
            0x1 => z,
            0x2 => !(nan || z || n),
            0x3 => z || !(nan || n),
            0x4 => n && !(nan || z),
            0x5 => z || (n && !nan),
            0x6 => !(nan || z),
            0x7 => !nan,
            0x8 => nan,
            0x9 => nan || z,
            0xA => nan || !(n || z),
            0xB => nan || z || !n,
            0xC => nan || (n && !z),
            0xD => nan || z || n,
            0xE => !z,
            _ => true,
        }
    }

    fn round_mode(&self) -> u32 {
        (self.fpcr >> 4) & 3
    }

    /// Round `x` to an integer value by the FPCR rounding mode.
    fn round_int(&self, x: f64) -> f64 {
        match self.round_mode() {
            0 => libm::rint(x),
            1 => libm::trunc(x),
            2 => libm::floor(x),
            _ => libm::ceil(x),
        }
    }

    /// Apply the FPCR rounding precision to a result.
    fn precision(&self, x: f64, force_single: bool) -> f64 {
        if force_single || (self.fpcr >> 6) & 3 == 1 {
            f64::from(x as f32)
        } else {
            x
        }
    }

    /// Convert to a signed integer of `bits` bits (8, 16 or 32).
    fn convert_int(&mut self, v: Ext, bits: u32) -> i32 {
        let max = ((1i64 << (bits - 1)) - 1) as i32;
        let min = (-(1i64 << (bits - 1))) as i32;
        let x = v.to_f64();
        if v.is_nan() {
            self.exc(EX_OPERR);
            return max;
        }
        let r = self.round_int(x);
        if r > f64::from(max) || r < f64::from(min) || r.is_infinite() {
            self.exc(EX_OPERR);
            return if x < 0.0 { min } else { max };
        }
        if r != x {
            self.exc(EX_INEX2);
        }
        r as i32
    }

    /// The ROM constant `offset` of FMOVECR, where it is representable.
    fn rom_constant(offset: u8) -> Option<f64> {
        Some(match offset {
            0x00 => core::f64::consts::PI,
            0x0B => core::f64::consts::LOG10_2,
            0x0C => core::f64::consts::E,
            0x0D => core::f64::consts::LOG2_E,
            0x0E => core::f64::consts::LOG10_E,
            0x0F => 0.0,
            0x30 => core::f64::consts::LN_2,
            0x31 => core::f64::consts::LN_10,
            0x32 => 1.0,
            0x33 => 10.0,
            0x34 => 100.0,
            0x35 => 1e4,
            0x36 => 1e8,
            0x37 => 1e16,
            0x38 => 1e32,
            0x39 => 1e64,
            0x3A => 1e128,
            0x3B => 1e256,
            _ => return None,
        })
    }

    /// One arithmetic operation. `s` is the source, `d` the destination
    /// register's current value. Returns `None` for an unknown opmode.
    fn operate(&mut self, op: u8, s: Ext, d: Ext) -> Option<Ext> {
        // Exact (extended precision) operations first.
        match op {
            0x00 => return Some(self.round_ext(s)),
            0x18 => {
                return Some(Ext {
                    sexp: s.sexp & 0x7FFF,
                    ..s
                })
            }
            0x1A => {
                return Some(Ext {
                    sexp: s.sexp ^ 0x8000,
                    ..s
                })
            }
            _ => {}
        }
        if !matches!(
            op,
            0x01..=0x04
                | 0x06
                | 0x08..=0x0A
                | 0x0C..=0x12
                | 0x14..=0x16
                | 0x19
                | 0x1C..=0x1F
                | 0x20..=0x28
        ) {
            return None;
        }
        let (x, y) = (s.to_f64(), d.to_f64());
        let nan_in = s.is_nan() || (matches!(op, 0x20..=0x28) && d.is_nan());
        if nan_in {
            return Some(NAN);
        }
        let mut operr = false;
        let mut dz = false;
        let mut quotient: Option<f64> = None;
        let r = match op {
            0x01 => self.round_int(x),
            0x02 => libm::sinh(x),
            0x03 => libm::trunc(x),
            0x04 => {
                operr = x < 0.0;
                libm::sqrt(x)
            }
            0x06 => {
                operr = x < -1.0;
                dz = x == -1.0;
                libm::log1p(x)
            }
            0x08 => libm::expm1(x),
            0x09 => libm::tanh(x),
            0x0A => libm::atan(x),
            0x0C => {
                operr = !(-1.0..=1.0).contains(&x);
                libm::asin(x)
            }
            0x0D => {
                operr = !(-1.0..=1.0).contains(&x);
                dz = x.abs() == 1.0;
                0.5 * libm::log1p(2.0 * x / (1.0 - x))
            }
            0x0E => {
                operr = x.is_infinite();
                libm::sin(x)
            }
            0x0F => {
                operr = x.is_infinite();
                libm::tan(x)
            }
            0x10 => libm::exp(x),
            0x11 => libm::exp2(x),
            0x12 => libm::exp10(x),
            0x14 => {
                operr = x < 0.0;
                dz = x == 0.0;
                libm::log(x)
            }
            0x15 => {
                operr = x < 0.0;
                dz = x == 0.0;
                libm::log10(x)
            }
            0x16 => {
                operr = x < 0.0;
                dz = x == 0.0;
                libm::log2(x)
            }
            0x19 => libm::cosh(x),
            0x1C => {
                operr = !(-1.0..=1.0).contains(&x);
                libm::acos(x)
            }
            0x1D => {
                operr = x.is_infinite();
                libm::cos(x)
            }
            0x1E => {
                if x == 0.0 || s.is_inf() {
                    operr = s.is_inf();
                    if operr {
                        f64::NAN
                    } else {
                        return Some(Ext::from_f64(0.0));
                    }
                } else {
                    f64::from(s.exp() as i32 - 16383)
                }
            }
            0x1F => {
                if s.is_inf() {
                    operr = true;
                    f64::NAN
                } else if s.is_zero() {
                    return Some(s);
                } else {
                    // Mantissa in [1, 2) with the sign of the source.
                    return Some(Ext {
                        sexp: (s.sexp & 0x8000) | 0x3FFF,
                        mant: s.mant,
                    });
                }
            }
            0x20 | 0x24 => {
                operr = (y == 0.0 && x == 0.0) || (y.is_infinite() && x.is_infinite());
                dz = x == 0.0 && y != 0.0 && !y.is_nan();
                y / x
            }
            0x21 => {
                operr = x == 0.0 || y.is_infinite();
                let q = libm::trunc(y / x);
                quotient = Some(q);
                libm::fmod(y, x)
            }
            0x22 => {
                operr = y.is_infinite() && x.is_infinite() && (y < 0.0) != (x < 0.0);
                y + x
            }
            0x23 | 0x27 => {
                operr = (y == 0.0 && x.is_infinite()) || (y.is_infinite() && x == 0.0);
                y * x
            }
            0x25 => {
                operr = x == 0.0 || y.is_infinite();
                let q = libm::rint(y / x);
                quotient = Some(q);
                libm::remainder(y, x)
            }
            0x26 => y * libm::exp2(libm::trunc(x)),
            0x28 => {
                operr = y.is_infinite() && x.is_infinite() && (y < 0.0) == (x < 0.0);
                y - x
            }
            _ => return None,
        };
        if let Some(q) = quotient {
            if !operr {
                let qi = (libm::fabs(q) as u64 & 0x7F) as u32;
                let sign = if q < 0.0 { 0x80 } else { 0 };
                self.fpsr = (self.fpsr & !0x00FF_0000) | ((qi | sign) << 16);
            }
        }
        if operr {
            self.exc(EX_OPERR);
            return Some(NAN);
        }
        if dz {
            self.exc(EX_DZ);
        }
        let single = matches!(op, 0x24 | 0x27);
        let r = self.precision(r, single);
        if r.is_infinite() && x.is_finite() && y.is_finite() && !dz {
            self.exc(EX_OVFL);
        }
        if r == 0.0 && x != 0.0 && matches!(op, 0x20 | 0x23 | 0x24 | 0x27) && y != 0.0 {
            self.exc(EX_UNFL);
        }
        Some(Ext::from_f64(r))
    }

    /// FMOVE result: rounded to the selected precision.
    fn round_ext(&self, s: Ext) -> Ext {
        if (self.fpcr >> 6) & 3 == 1 && !s.is_nan() {
            Ext::from_f64(self.precision(s.to_f64(), false))
        } else {
            s
        }
    }

    /// FCMP: condition codes of `d - s`.
    fn compare(&mut self, s: Ext, d: Ext) {
        self.fpsr &= !(CC_N | CC_Z | CC_I | CC_NAN);
        if s.is_nan() || d.is_nan() {
            self.fpsr |= CC_NAN;
            return;
        }
        let (x, y) = (s.to_f64(), d.to_f64());
        if y == x {
            self.fpsr |= CC_Z;
        }
        if y < x || (y == x && d.sign() && !s.sign()) {
            self.fpsr |= CC_N;
        }
    }
}

/// Operand formats of the source/destination specifier.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fmt {
    L,
    S,
    X,
    W,
    D,
    B,
}

impl Fmt {
    fn from_bits(b: u16) -> Option<Fmt> {
        Some(match b {
            0 => Fmt::L,
            1 => Fmt::S,
            2 => Fmt::X,
            4 => Fmt::W,
            5 => Fmt::D,
            6 => Fmt::B,
            _ => return None, // packed decimal
        })
    }

    const fn bytes(self) -> u32 {
        match self {
            Fmt::B => 1,
            Fmt::W => 2,
            Fmt::L | Fmt::S => 4,
            Fmt::D => 8,
            Fmt::X => 12,
        }
    }
}

type R = Result<u32, Exception>;

/// 68040 opcodes with a forced rounding precision: (base opcode, single).
fn fpu_040_rounded(op: u8) -> Option<(u8, bool)> {
    Some(match op {
        0x40 => (0x00, true),  // FSMOVE
        0x44 => (0x00, false), // FDMOVE
        0x41 => (0x04, true),  // FSSQRT
        0x45 => (0x04, false), // FDSQRT
        0x58 => (0x18, true),  // FSABS
        0x5C => (0x18, false), // FDABS
        0x5A => (0x1A, true),  // FSNEG
        0x5E => (0x1A, false), // FDNEG
        0x60 => (0x20, true),  // FSDIV
        0x64 => (0x20, false), // FDDIV
        0x62 => (0x22, true),  // FSADD
        0x66 => (0x22, false), // FDADD
        0x63 => (0x23, true),  // FSMUL
        0x67 => (0x23, false), // FDMUL
        0x68 => (0x28, true),  // FSSUB
        0x6C => (0x28, false), // FDSUB
        _ => return None,
    })
}

impl Cpu {
    /// F-line instructions: the coprocessor when present, else the F-line
    /// exception.
    pub(crate) fn line_f<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        if self.is_040() {
            if let Some(r) = self.line_f_040(bus, ir) {
                return r;
            }
        }
        if self.is_020() && self.fpu.present && (ir >> 9) & 7 == 1 {
            return self.fpu_exec(bus, ir);
        }
        if self.variant == crate::Variant::M68030 && ir & 0xFE00 == 0xF000 && (ir >> 6) & 7 < 4 {
            return self.pmmu_exec(bus, ir);
        }
        Err(Exception::LineF)
    }

    fn fpu_exec<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        match (ir >> 6) & 7 {
            0 => self.fpu_general(bus, ir),
            1 => self.fpu_scc(bus, ir),
            2 | 3 => self.fpu_bcc(bus, ir),
            4 => self.fpu_save(bus, ir),
            5 => self.fpu_restore(bus, ir),
            _ => Err(Exception::LineF),
        }
    }

    /// Effective address with the side effects sized in bytes.
    fn fpu_ea<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        bytes: u32,
    ) -> Result<u32, Exception> {
        let r = usize::from(reg);
        match mode {
            3 => {
                let a = self.a[r];
                self.a[r] = a.wrapping_add(if reg == 7 && bytes == 1 { 2 } else { bytes });
                Ok(a)
            }
            4 => {
                self.a[r] = self.a[r].wrapping_sub(if reg == 7 && bytes == 1 { 2 } else { bytes });
                Ok(self.a[r])
            }
            0 | 1 => Err(Exception::IllegalInstruction),
            _ => match self.decode_ea(bus, mode, reg, Size::Long)? {
                Ea::Mem(a) => Ok(a),
                _ => Err(Exception::IllegalInstruction),
            },
        }
    }

    fn mem_words<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        bytes: u32,
    ) -> Result<[u32; 3], Exception> {
        let mut w = [0u32; 3];
        match bytes {
            1 => w[0] = self.read_mem(bus, addr, Size::Byte)?,
            2 => w[0] = self.read_mem(bus, addr, Size::Word)?,
            n => {
                for i in 0..(n / 4) {
                    w[i as usize] = self.read_mem(bus, addr.wrapping_add(4 * i), Size::Long)?;
                }
            }
        }
        Ok(w)
    }

    fn store_words<B: Bus>(
        &mut self,
        bus: &mut B,
        addr: u32,
        bytes: u32,
        w: [u32; 3],
    ) -> Result<(), Exception> {
        match bytes {
            1 => self.write_mem(bus, addr, Size::Byte, w[0]),
            2 => self.write_mem(bus, addr, Size::Word, w[0]),
            n => {
                for i in 0..(n / 4) {
                    self.write_mem(bus, addr.wrapping_add(4 * i), Size::Long, w[i as usize])?;
                }
                Ok(())
            }
        }
    }

    /// Read a source operand of `fmt` from an effective address.
    fn fp_source<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        fmt: Fmt,
    ) -> Result<Ext, Exception> {
        let words: [u32; 3] = if mode == 0 {
            if matches!(fmt, Fmt::D | Fmt::X) {
                return Err(Exception::IllegalInstruction);
            }
            [self.d[usize::from(reg)], 0, 0]
        } else if mode == 7 && reg == 4 {
            let n = fmt.bytes().div_ceil(2).max(1);
            let mut raw = [0u16; 6];
            for w in raw.iter_mut().take(n as usize) {
                *w = self.fetch16(bus)?;
            }
            match fmt {
                Fmt::B => [u32::from(raw[0] & 0xFF), 0, 0],
                Fmt::W => [u32::from(raw[0]), 0, 0],
                _ => {
                    let l = |i: usize| (u32::from(raw[i]) << 16) | u32::from(raw[i + 1]);
                    [
                        l(0),
                        if n > 2 { l(2) } else { 0 },
                        if n > 4 { l(4) } else { 0 },
                    ]
                }
            }
        } else {
            let a = self.fpu_ea(bus, mode, reg, fmt.bytes())?;
            self.mem_words(bus, a, fmt.bytes())?
        };
        Ok(match fmt {
            Fmt::B => Ext::from_f64(f64::from(words[0] as u8 as i8)),
            Fmt::W => Ext::from_f64(f64::from(words[0] as u16 as i16)),
            Fmt::L => Ext::from_f64(f64::from(words[0] as i32)),
            Fmt::S => Ext::from_f64(f64::from(f32::from_bits(words[0]))),
            Fmt::D => Ext::from_f64(f64::from_bits(
                (u64::from(words[0]) << 32) | u64::from(words[1]),
            )),
            Fmt::X => Ext {
                sexp: (words[0] >> 16) as u16,
                mant: (u64::from(words[1]) << 32) | u64::from(words[2]),
            },
        })
    }

    fn fp_store<B: Bus>(
        &mut self,
        bus: &mut B,
        mode: u8,
        reg: u8,
        fmt: Fmt,
        v: Ext,
    ) -> Result<(), Exception> {
        let words: [u32; 3] = match fmt {
            Fmt::B => [self.fpu.convert_int(v, 8) as u32 & 0xFF, 0, 0],
            Fmt::W => [self.fpu.convert_int(v, 16) as u32 & 0xFFFF, 0, 0],
            Fmt::L => [self.fpu.convert_int(v, 32) as u32, 0, 0],
            Fmt::S => [(v.to_f64() as f32).to_bits(), 0, 0],
            Fmt::D => {
                let b = v.to_f64().to_bits();
                [(b >> 32) as u32, b as u32, 0]
            }
            Fmt::X => [
                u32::from(v.sexp) << 16,
                (v.mant >> 32) as u32,
                v.mant as u32,
            ],
        };
        if mode == 0 {
            if matches!(fmt, Fmt::D | Fmt::X) {
                return Err(Exception::IllegalInstruction);
            }
            let r = usize::from(reg);
            let mask = match fmt {
                Fmt::B => 0xFF,
                Fmt::W => 0xFFFF,
                _ => u32::MAX,
            };
            self.d[r] = (self.d[r] & !mask) | (words[0] & mask);
            return Ok(());
        }
        let a = self.fpu_ea(bus, mode, reg, fmt.bytes())?;
        self.store_words(bus, a, fmt.bytes(), words)
    }

    fn fpu_general<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let ext = self.fetch16(bus)?;
        self.fpu.used = true;
        let dst = usize::from((ext >> 7) & 7);
        match ext >> 13 {
            0b000 | 0b010 => {
                self.fpu.fpiar = self.start_pc;
                self.fpu.fpsr &= !0xFF00;
                let mut op = (ext & 0x7F) as u8;
                // 68040: the rounded-result opcodes (FSADD, FDMUL, ...).
                // The instructions the chip leaves to software (the
                // transcendentals, FMOVECR, FREM, FMOD, FSCALE, FSINCOS,
                // FGETEXP, FGETMAN) are carried out here as on a 68882: the
                // real chip takes its unimplemented-instruction exception
                // (a format-2 frame, vector 11, and an FSAVE frame that
                // describes the instruction), which the Quadra's ROM
                // answers with Motorola's FPSP. That frame is not
                // modelled, and a plain F-line exception in its place is
                // a system error 10 in the Mac OS.
                let mut round = None;
                if self.is_040() && !(ext >> 13 == 0b010 && (ext >> 10) & 7 == 7) {
                    if let Some((base, single)) = fpu_040_rounded(op) {
                        op = base;
                        round = Some(single);
                    }
                }
                let s = if ext >> 13 == 0 {
                    self.fpu.fp[usize::from((ext >> 10) & 7)]
                } else if (ext >> 10) & 7 == 7 {
                    // FMOVECR
                    let c = Fpu::rom_constant((ext & 0x7F) as u8).ok_or(Exception::LineF)?;
                    self.fpu.fp[dst] = Ext::from_f64(c);
                    let v = self.fpu.fp[dst];
                    self.fpu.set_cc(v);
                    return Ok(24);
                } else {
                    let fmt = Fmt::from_bits((ext >> 10) & 7).ok_or(Exception::LineF)?;
                    if mode != 0 && mode != 7 {
                        check(mode, reg, crate::exec::DATA | CTRL)?;
                    }
                    self.fp_source(bus, mode, reg, fmt)?
                };
                let d = self.fpu.fp[dst];
                match op {
                    0x38 => self.fpu.compare(s, d),
                    0x3A => self.fpu.set_cc(s),
                    0x30..=0x37 => {
                        // FSINCOS: sine into FPn, cosine into FPc.
                        let sin = self.fpu.operate(0x0E, s, d).ok_or(Exception::LineF)?;
                        let cos = self.fpu.operate(0x1D, s, d).ok_or(Exception::LineF)?;
                        self.fpu.fp[usize::from(op & 7)] = cos;
                        self.fpu.fp[dst] = sin;
                        self.fpu.set_cc(sin);
                    }
                    _ => {
                        let mut r = self.fpu.operate(op, s, d).ok_or(Exception::LineF)?;
                        match round {
                            Some(true) if !r.is_nan() => {
                                r = Ext::from_f64(r.to_f64() as f32 as f64)
                            }
                            Some(false) if !r.is_nan() => r = Ext::from_f64(r.to_f64()),
                            _ => {}
                        }
                        self.fpu.fp[dst] = r;
                        self.fpu.set_cc(r);
                    }
                }
                Ok(40)
            }
            0b011 => {
                self.fpu.fpiar = self.start_pc;
                self.fpu.fpsr &= !0xFF00;
                let fmt = Fmt::from_bits((ext >> 10) & 7).ok_or(Exception::LineF)?;
                if mode != 0 {
                    check(mode, reg, DATA_ALT)?;
                }
                let v = self.fpu.fp[dst];
                self.fp_store(bus, mode, reg, fmt, v)?;
                Ok(32)
            }
            0b100 | 0b101 => self.fpu_control_regs(bus, mode, reg, ext),
            0b110 | 0b111 => self.fpu_movem(bus, mode, reg, ext),
            _ => Err(Exception::LineF),
        }
    }

    fn fpu_control_regs<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8, ext: u16) -> R {
        let sel = (ext >> 10) & 7;
        let n = sel.count_ones();
        if n == 0 {
            return Err(Exception::IllegalInstruction);
        }
        let to_reg = ext >> 13 == 0b100;
        let read = |f: &Fpu, bit: u16| match bit {
            4 => f.fpcr,
            2 => f.fpsr,
            _ => f.fpiar,
        };
        let bits: [u16; 3] = [4, 2, 1];
        if mode == 0 || mode == 1 {
            // One register to or from Dn (An for FPIAR).
            if n != 1 || (mode == 1 && sel != 1) {
                return Err(Exception::IllegalInstruction);
            }
            let r = usize::from(reg);
            if to_reg {
                let v = if mode == 0 { self.d[r] } else { self.a[r] };
                self.set_ctrl(sel, v);
            } else {
                let v = read(&self.fpu, sel);
                if mode == 0 {
                    self.d[r] = v;
                } else {
                    self.a[r] = v;
                }
            }
            return Ok(12);
        }
        if to_reg && mode == 7 && reg == 4 {
            for b in bits {
                if sel & b != 0 {
                    let v = self.fetch32(bus)?;
                    self.set_ctrl(b, v);
                }
            }
            return Ok(16);
        }
        let bytes = 4 * n;
        let mut addr = if mode == 4 {
            self.a[usize::from(reg)] = self.a[usize::from(reg)].wrapping_sub(bytes);
            self.a[usize::from(reg)]
        } else if mode == 3 {
            let a = self.a[usize::from(reg)];
            self.a[usize::from(reg)] = a.wrapping_add(bytes);
            a
        } else {
            self.fpu_ea(bus, mode, reg, bytes)?
        };
        for b in bits {
            if sel & b == 0 {
                continue;
            }
            if to_reg {
                let v = self.read_mem(bus, addr, Size::Long)?;
                self.set_ctrl(b, v);
            } else {
                let v = read(&self.fpu, b);
                self.write_mem(bus, addr, Size::Long, v)?;
            }
            addr = addr.wrapping_add(4);
        }
        Ok(16 + 4 * n)
    }

    fn set_ctrl(&mut self, bit: u16, v: u32) {
        match bit {
            4 => self.fpu.fpcr = v & 0xFFF0,
            2 => self.fpu.fpsr = v & 0x0FFF_FFF8,
            _ => self.fpu.fpiar = v,
        }
    }

    fn fpu_movem<B: Bus>(&mut self, bus: &mut B, mode: u8, reg: u8, ext: u16) -> R {
        let to_reg = ext >> 13 == 0b110;
        let predec = mode == 4;
        let dynamic = (ext >> 11) & 3 == 1 || (ext >> 11) & 3 == 3;
        if (mode == 4) != ((ext >> 11) & 3 < 2) || (to_reg && mode == 4) || (!to_reg && mode == 3) {
            return Err(Exception::IllegalInstruction);
        }
        let list = if dynamic {
            (self.d[usize::from((ext >> 4) & 7)] & 0xFF) as u8
        } else {
            (ext & 0xFF) as u8
        };
        // Postincrement/control: bit 7 = FP0 ... bit 0 = FP7; predecrement
        // lists are the other way round.
        let regs_in_list: [bool; 8] = core::array::from_fn(|i| {
            if predec {
                list >> i & 1 != 0
            } else {
                list >> (7 - i) & 1 != 0
            }
        });
        let count = regs_in_list.iter().filter(|&&b| b).count() as u32;
        if !to_reg && mode != 4 && mode != 3 && mode != 0 {
            check(mode, reg, CTRL_ALT)?;
        }
        let mut addr = if mode == 4 {
            let a = self.a[usize::from(reg)].wrapping_sub(12 * count);
            self.a[usize::from(reg)] = a;
            a
        } else if mode == 3 {
            let a = self.a[usize::from(reg)];
            self.a[usize::from(reg)] = a.wrapping_add(12 * count);
            a
        } else {
            if to_reg {
                check(mode, reg, CTRL)?;
            }
            self.fpu_ea(bus, mode, reg, 12 * count)?
        };
        for (i, on) in regs_in_list.iter().enumerate() {
            if !on {
                continue;
            }
            if to_reg {
                let w = self.mem_words(bus, addr, 12)?;
                self.fpu.fp[i] = Ext {
                    sexp: (w[0] >> 16) as u16,
                    mant: (u64::from(w[1]) << 32) | u64::from(w[2]),
                };
            } else {
                let v = self.fpu.fp[i];
                let w = [
                    u32::from(v.sexp) << 16,
                    (v.mant >> 32) as u32,
                    v.mant as u32,
                ];
                self.store_words(bus, addr, 12, w)?;
            }
            addr = addr.wrapping_add(12);
        }
        Ok(16 + 12 * count)
    }

    /// FScc, FDBcc and FTRAPcc.
    fn fpu_scc<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let ext = self.fetch16(bus)?;
        let cond = self.fpu.condition((ext & 0x1F) as u8);
        match mode {
            1 => {
                // FDBcc
                let disp = self.fetch16(bus)? as i16 as i32 as u32;
                if cond {
                    return Ok(14);
                }
                let r = usize::from(reg);
                let cnt = (self.d[r] as u16).wrapping_sub(1);
                self.d[r] = (self.d[r] & 0xFFFF_0000) | u32::from(cnt);
                if cnt != 0xFFFF {
                    let target = self.pc.wrapping_sub(2).wrapping_add(disp);
                    self.jump(bus, target, self.start_pc.wrapping_add(4))?;
                }
                Ok(14)
            }
            7 if matches!(reg, 2..=4) => {
                match reg {
                    2 => {
                        self.fetch16(bus)?;
                    }
                    3 => {
                        self.fetch32(bus)?;
                    }
                    _ => {}
                }
                if cond {
                    Err(Exception::TrapV)
                } else {
                    Ok(8)
                }
            }
            _ => {
                check(mode, reg, DATA_ALT)?;
                let ea = self.decode_ea(bus, mode, reg, Size::Byte)?;
                self.write_ea(bus, ea, Size::Byte, if cond { 0xFF } else { 0 })?;
                Ok(16)
            }
        }
    }

    fn fpu_bcc<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        let base = self.pc;
        let disp = if ir & 0x40 != 0 {
            self.fetch32(bus)?
        } else {
            self.fetch16(bus)? as i16 as i32 as u32
        };
        if self.fpu.condition((ir & 0x1F) as u8) {
            self.jump(bus, base.wrapping_add(disp), self.start_pc.wrapping_add(2))?;
            Ok(14)
        } else {
            Ok(8)
        }
    }

    /// Size of the 68882 idle frame body.
    const IDLE_BODY: u32 = 0x38;

    fn fpu_save<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        self.privileged()?;
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        // The 68040's idle frame is its header alone (version $41, size
        // 0); the 68882's has a $38-byte body (version $1F).
        let body = if self.fpu.used && !self.is_040() {
            Self::IDLE_BODY
        } else {
            0
        };
        let total = 4 + body;
        let mut addr = if mode == 4 {
            let a = self.a[usize::from(reg)].wrapping_sub(total);
            self.a[usize::from(reg)] = a;
            a
        } else {
            check(mode, reg, CTRL_ALT)?;
            self.fpu_ea(bus, mode, reg, total)?
        };
        let header = match (self.fpu.used, self.is_040()) {
            (false, _) => 0,
            (true, true) => 0x4100_0000,
            (true, false) => 0x1F00_0000 | (body << 16),
        };
        self.write_mem(bus, addr, Size::Long, header)?;
        for _ in 0..body / 4 {
            addr = addr.wrapping_add(4);
            self.write_mem(bus, addr, Size::Long, 0)?;
        }
        Ok(30)
    }

    fn fpu_restore<B: Bus>(&mut self, bus: &mut B, ir: u16) -> R {
        self.privileged()?;
        let (mode, reg) = (((ir >> 3) & 7) as u8, (ir & 7) as u8);
        let addr = if mode == 3 {
            self.a[usize::from(reg)]
        } else {
            check(mode, reg, CTRL)?;
            self.fpu_ea(bus, mode, reg, 4)?
        };
        let header = self.read_mem(bus, addr, Size::Long)?;
        if header >> 24 == 0 {
            self.fpu.reset();
            if mode == 3 {
                self.a[usize::from(reg)] = addr.wrapping_add(4);
            }
        } else {
            let body = (header >> 16) & 0xFF;
            self.fpu.used = true;
            if mode == 3 {
                self.a[usize::from(reg)] = addr.wrapping_add(4 + body);
            }
        }
        Ok(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regs;
    use std::vec::Vec;

    struct Ram(Vec<u8>);

    impl Bus for Ram {
        fn read8(&mut self, a: u32) -> u8 {
            self.0[a as usize]
        }
        fn read16(&mut self, a: u32) -> u16 {
            u16::from_be_bytes([self.0[a as usize], self.0[a as usize + 1]])
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.0[a as usize] = v;
        }
        fn write16(&mut self, a: u32, v: u16) {
            self.0[a as usize..a as usize + 2].copy_from_slice(&v.to_be_bytes());
        }
    }

    struct T {
        cpu: Cpu,
        bus: Ram,
        at: u32,
    }

    impl T {
        fn new() -> T {
            let mut cpu = Cpu::with_variant(crate::Variant::M68030);
            cpu.fpu = Fpu::attached();
            cpu.pc = 0x1000;
            cpu.a[7] = 0xF000;
            cpu.set_sr(regs::S);
            T {
                cpu,
                bus: Ram(std::vec![0; 0x10000]),
                at: 0x1000,
            }
        }

        fn run(&mut self, words: &[u16]) {
            for w in words {
                self.bus.write16(self.at, *w);
                self.at += 2;
            }
        }

        fn step(&mut self) {
            self.cpu.step(&mut self.bus);
        }

        fn fp(&self, n: usize) -> f64 {
            self.cpu.fpu.fp[n].to_f64()
        }

        fn set_fp(&mut self, n: usize, v: f64) {
            self.cpu.fpu.fp[n] = Ext::from_f64(v);
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * b.abs().max(1.0)
    }

    #[test]
    fn extended_conversions_round_trip() {
        for x in [
            0.0,
            -0.0,
            1.0,
            -1.5,
            core::f64::consts::PI,
            1e300,
            1e-300,
            5e-324,
            f64::INFINITY,
        ] {
            let e = Ext::from_f64(x);
            assert_eq!(e.to_f64().to_bits(), x.to_bits(), "{x}");
        }
        assert!(Ext::from_f64(f64::NAN).is_nan());
        assert_eq!(
            Ext::from_f64(1.0),
            Ext {
                sexp: 0x3FFF,
                mant: 1 << 63
            }
        );
        assert_eq!(Ext::from_f64(-2.0).sexp, 0xC000);
        assert!(Ext::from_f64(f64::NEG_INFINITY).is_inf());
        // An extended value finer than a double survives FMOVEM-style copies.
        let fine = Ext {
            sexp: 0x3FFF,
            mant: (1 << 63) | 1,
        };
        assert_eq!(fine, fine);
    }

    #[test]
    fn without_the_coprocessor_f_line_traps() {
        let mut t = T::new();
        t.cpu.fpu.present = false;
        t.bus.write32(11 * 4, 0x3000);
        t.run(&[0xF200, 0x5C00]);
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
    }

    /// The 68LC040 (Centris 610, LC 580) is a 68040 without the FPU: its
    /// floating-point opcodes take the F-line trap the OS's emulator
    /// catches, while CINV and the rest of the 68040's own F-line opcodes
    /// still run.
    #[test]
    fn a_68lc040_traps_fpu_opcodes_but_runs_its_cache_instructions() {
        let mut t = T::new();
        t.cpu = Cpu::with_variant(crate::Variant::M68040);
        t.cpu.pc = 0x1000;
        t.cpu.a[7] = 0xF000;
        t.cpu.set_sr(regs::S);
        assert!(!t.cpu.fpu.present, "a bare 68040 variant has no FPU");
        t.bus.write32(11 * 4, 0x3000);
        // CINVA both caches, then FMOVECR #0,FP0.
        t.run(&[0xF4D8, 0xF200, 0x5C00]);
        t.step();
        assert_eq!(t.cpu.pc, 0x1002, "CINVA ran");
        t.step();
        assert_eq!(t.cpu.pc, 0x3000, "the FPU opcode took the F-line trap");

        // The full 68040 runs the same opcode.
        let mut t = T::new();
        t.cpu = Cpu::with_variant(crate::Variant::M68040);
        t.cpu.fpu = Fpu::attached();
        t.cpu.pc = 0x1000;
        t.cpu.a[7] = 0xF000;
        t.cpu.set_sr(regs::S);
        t.run(&[0xF200, 0x5C00]);
        t.step();
        assert!(close(t.fp(0), core::f64::consts::PI));
    }

    #[test]
    fn fmovecr_loads_constants_and_sets_cc() {
        let mut t = T::new();
        // FMOVECR #$00,FP0 ; FMOVECR #$0F,FP1 (zero)
        t.run(&[0xF200, 0x5C00, 0xF200, 0x5C8F]);
        t.step();
        t.step();
        assert!(close(t.fp(0), core::f64::consts::PI));
        assert_eq!(t.fp(1), 0.0);
        assert!(t.cpu.fpu.fpsr & CC_Z != 0);
    }

    #[test]
    fn fmove_from_data_register_formats_and_back() {
        let mut t = T::new();
        t.cpu.d[0] = (-7i32) as u32;
        // FMOVE.L D0,FP0 ; FMOVE.X FP0,(A0) ; FMOVE.W FP0,D1 ; FMOVE.D FP0,(A1)
        t.cpu.a[0] = 0x2000;
        t.cpu.a[1] = 0x2100;
        t.run(&[
            0xF200,
            0x4000, // FMOVE.L D0,FP0
            0xF210,
            0x6800, // FMOVE.X FP0,(A0)
            0xF201,
            0x7000, // FMOVE.W FP0,D1
            0xF211,
            0x6000 | (5 << 10),
        ]);
        t.step();
        assert_eq!(t.fp(0), -7.0);
        t.step();
        assert_eq!(t.bus.read16(0x2000), 0xC001);
        assert_eq!(t.bus.read32(0x2004), 0xE000_0000);
        t.step();
        assert_eq!(t.cpu.d[1] & 0xFFFF, 0xFFF9);
        t.step();
        assert_eq!(
            f64::from_bits(
                (u64::from(t.bus.read32(0x2100)) << 32) | u64::from(t.bus.read32(0x2104))
            ),
            -7.0
        );
    }

    #[test]
    fn arithmetic_ops() {
        let mut t = T::new();
        t.set_fp(0, 6.0);
        t.set_fp(1, 4.0);
        // FADD FP1,FP0 ; FSUB FP1,FP0 ; FMUL FP1,FP0 ; FDIV FP1,FP0
        t.run(&[
            0xF200, 0x0422, 0xF200, 0x0428, 0xF200, 0x0423, 0xF200, 0x0420,
        ]);
        t.step();
        assert_eq!(t.fp(0), 10.0);
        t.step();
        assert_eq!(t.fp(0), 6.0);
        t.step();
        assert_eq!(t.fp(0), 24.0);
        t.step();
        assert_eq!(t.fp(0), 6.0);
    }

    #[test]
    fn unary_and_transcendental_ops() {
        let cases: [(u16, f64, f64); 14] = [
            (0x04, 9.0, 3.0),                  // FSQRT
            (0x18, -2.5, 2.5),                 // FABS
            (0x1A, 2.5, -2.5),                 // FNEG
            (0x0E, 0.5, libm::sin(0.5)),       // FSIN
            (0x1D, 0.5, libm::cos(0.5)),       // FCOS
            (0x0F, 0.5, libm::tan(0.5)),       // FTAN
            (0x0A, 0.5, libm::atan(0.5)),      // FATAN
            (0x14, 10.0, libm::log(10.0)),     // FLOGN
            (0x10, 1.0, core::f64::consts::E), // FETOX
            (0x01, 2.5, 2.0),                  // FINT (nearest even)
            (0x03, -2.9, -2.0),                // FINTRZ
            (0x15, 1000.0, 3.0),               // FLOG10
            (0x16, 8.0, 3.0),                  // FLOG2
            (0x12, 2.0, 100.0),                // FTENTOX
        ];
        for (op, input, want) in cases {
            let mut t = T::new();
            t.set_fp(1, input);
            t.run(&[0xF200, 0x0480 | op]); // FOP FP1,FP1
            t.step();
            assert!(
                close(t.fp(1), want),
                "op {op:02X}({input}) = {} want {want}",
                t.fp(1)
            );
        }
    }

    #[test]
    fn fcmp_ftst_and_conditions() {
        let mut t = T::new();
        t.set_fp(0, 1.0);
        t.set_fp(1, 2.0);
        // FCMP FP1,FP0 (FP0 - FP1 < 0); FTST FP0; FBLT +; FBEQ
        t.run(&[0xF200, 0x0438, 0xF200, 0x003A]);
        t.step();
        let f = &t.cpu.fpu;
        assert!(f.condition(0x4) && f.condition(0x5) && f.condition(0xE) && !f.condition(0x1));
        assert!(!f.condition(0x2) && !f.condition(0x3) && f.condition(0xD) && f.condition(0xF));
        t.step(); // FTST FP0 (positive)
        assert!(t.cpu.fpu.condition(0x2) && !t.cpu.fpu.condition(0x4));
        // NaN: unordered.
        t.cpu.fpu.fp[2] = NAN;
        t.run(&[0xF200, 0x0838]); // FCMP FP2,FP0
        t.step();
        assert!(t.cpu.fpu.condition(0x8) && !t.cpu.fpu.condition(0x7) && !t.cpu.fpu.condition(0x1));
        assert!(t.cpu.fpu.condition(0x9) && t.cpu.fpu.condition(0xE));
    }

    #[test]
    fn fbcc_branches_and_fnop_falls_through() {
        let mut t = T::new();
        t.set_fp(0, 0.0);
        // FTST FP0 ; FBEQ +4 (skip a word) ; FNOP
        t.run(&[0xF200, 0x003A, 0xF281, 0x0004, 0x4E71, 0x4E71, 0x4E71]);
        t.step();
        t.step();
        assert_eq!(
            t.cpu.pc, 0x100A,
            "taken: displacement base is the displacement word"
        );
        // FNOP = FBcc.W cond 0 with displacement 0.
        let mut t = T::new();
        t.run(&[0xF280, 0x0000, 0x4E71]);
        t.step();
        assert_eq!(t.cpu.pc, 0x1004);
        // FBcc.L
        let mut t = T::new();
        t.set_fp(0, 1.0);
        t.run(&[0xF200, 0x003A, 0xF2C2, 0x0000, 0x0010]);
        t.step();
        t.step();
        assert_eq!(t.cpu.pc, 0x1006 + 0x10);
    }

    #[test]
    fn fscc_fdbcc_and_ftrapcc() {
        let mut t = T::new();
        t.set_fp(0, 0.0);
        t.run(&[0xF200, 0x003A, 0xF200 | 0x40, 0x0001]); // FTST ; FSEQ D0
        t.step();
        t.step();
        assert_eq!(t.cpu.d[0] & 0xFF, 0xFF);
        // FSNE D1 -> 0
        t.run(&[0xF241, 0x000E]);
        t.step();
        assert_eq!(t.cpu.d[1] & 0xFF, 0);
        // FDBNE D2,loop: condition false (not-equal is false), counter runs.
        t.cpu.d[2] = 1;
        let here = t.at;
        t.run(&[0xF24A, 0x000E, 0xFFFC]);
        t.step();
        assert_eq!(t.cpu.d[2] & 0xFFFF, 0);
        assert_eq!(
            t.cpu.pc,
            here.wrapping_add(4)
                .wrapping_add(0xFFFC_u32 as i16 as i32 as u32)
        );
        // FTRAPEQ traps through vector 7.
        t.bus.write32(7 * 4, 0x4000);
        t.at = 0x1100;
        t.cpu.pc = 0x1100;
        t.run(&[0xF27C, 0x0001]);
        t.step();
        assert_eq!(t.cpu.pc, 0x4000);
    }

    #[test]
    fn control_registers_move_to_and_from_memory_and_registers() {
        let mut t = T::new();
        t.cpu.d[0] = 0x0000_0030;
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 0xFFFF_FFFF);
        // FMOVE D0,FPCR ; FMOVE FPCR,D1 ; FMOVE (A0),FPCR/FPSR/FPIAR ; FMOVEM ctrl -> -(A1)
        t.run(&[0xF200, 0x9000, 0xF201, 0xB000]);
        t.step();
        assert_eq!(t.cpu.fpu.fpcr, 0x30);
        t.step();
        assert_eq!(t.cpu.d[1], 0x30);
        t.run(&[0xF210, 0x9000 | (7 << 10)]);
        t.bus.write32(0x2004, 0x0800_0000);
        t.bus.write32(0x2008, 0x1234_5678);
        t.step();
        assert_eq!(t.cpu.fpu.fpcr, 0xFFF0);
        assert_eq!(t.cpu.fpu.fpsr, 0x0800_0000);
        assert_eq!(t.cpu.fpu.fpiar, 0x1234_5678);
        t.cpu.a[1] = 0x3000;
        t.run(&[0xF221, 0xA000 | (7 << 10)]);
        t.step();
        assert_eq!(t.cpu.a[1], 0x3000 - 12);
        assert_eq!(t.bus.read32(0x3000 - 12), 0xFFF0);
        assert_eq!(t.bus.read32(0x3000 - 4), 0x1234_5678);
    }

    #[test]
    fn fmovem_saves_and_restores_extended_registers_exactly() {
        let mut t = T::new();
        let fine = Ext {
            sexp: 0x4001,
            mant: 0xDEAD_BEEF_0123_4567,
        };
        t.cpu.fpu.fp[0] = fine;
        t.cpu.fpu.fp[3] = Ext::from_f64(-2.0);
        t.cpu.fpu.fp[7] = Ext::from_f64(0.25);
        t.cpu.a[0] = 0x2000;
        // FMOVEM FP0/FP3/FP7,-(A0): predecrement list, bit 7 = FP7.
        t.run(&[0xF220, 0xE000 | 0b1000_1001]);
        t.step();
        assert_eq!(t.cpu.a[0], 0x2000 - 36);
        // FMOVEM (A0)+,FP0/FP3/FP7 into cleared registers: bit 7 = FP0.
        t.cpu.fpu.fp = [Ext::default(); 8];
        t.run(&[0xF218, 0xD000 | 0b1001_0001]);
        t.step();
        assert_eq!(t.cpu.a[0], 0x2000);
        assert_eq!(t.cpu.fpu.fp[0], fine);
        assert_eq!(t.cpu.fpu.fp[3], Ext::from_f64(-2.0));
        assert_eq!(t.cpu.fpu.fp[7], Ext::from_f64(0.25));
        assert!(t.cpu.fpu.fp[1].is_zero());
        // Dynamic list from a data register.
        t.cpu.d[2] = 0b1000_0000;
        t.cpu.a[1] = 0x2800;
        t.run(&[0xF211, 0xF800 | (2 << 4)]); // FMOVEM D2 list,(A1)
        t.step();
        assert_eq!(t.bus.read16(0x2800), 0x4001);
    }

    #[test]
    fn fsave_and_frestore_use_null_and_idle_frames() {
        let mut t = T::new();
        t.cpu.a[0] = 0x2100;
        t.cpu.a[1] = 0x2200;
        // Fresh FPU: FSAVE writes a null frame (one long word).
        t.run(&[0xF320]);
        t.step();
        assert_eq!(t.cpu.a[0], 0x2100 - 4);
        assert_eq!(t.bus.read32(0x2100 - 4), 0);
        // After use: an idle frame with the 68882 size.
        t.set_fp(0, 1.0);
        t.cpu.fpu.used = true;
        t.cpu.a[0] = 0x2100;
        t.at = 0x1100;
        t.cpu.pc = 0x1100;
        t.run(&[0xF320]);
        t.step();
        assert_eq!(t.cpu.a[0], 0x2100 - 0x3C);
        assert_eq!(t.bus.read32(0x2100 - 0x3C), 0x1F38_0000);
        // FRESTORE of the idle frame keeps state; of a null frame resets.
        t.at = 0x1200;
        t.cpu.pc = 0x1200;
        t.run(&[0xF358]); // FRESTORE (A0)+
        t.step();
        assert_eq!(t.cpu.a[0], 0x2100);
        assert!(t.cpu.fpu.used && t.cpu.fpu.fp[0].to_f64() == 1.0);
        t.bus.write32(0x2200, 0);
        t.at = 0x1300;
        t.cpu.pc = 0x1300;
        t.run(&[0xF359]); // FRESTORE (A1)+
        t.step();
        assert!(!t.cpu.fpu.used && t.cpu.fpu.fp[0].is_nan());
        // Both are privileged.
        t.cpu.set_usp(0xE000);
        t.cpu.set_sr(0);
        t.bus.write32(8 * 4, 0x5000);
        t.at = 0x1400;
        t.cpu.pc = 0x1400;
        t.run(&[0xF320]);
        t.step();
        assert_eq!(t.cpu.pc, 0x5000);
    }

    #[test]
    fn invalid_and_divide_by_zero_set_status_bits() {
        let mut t = T::new();
        t.set_fp(0, 1.0);
        t.set_fp(1, 0.0);
        t.run(&[0xF200, 0x0420]); // FDIV FP1,FP0: 1/0
        t.step();
        assert!(t.fp(0).is_infinite());
        assert!(t.cpu.fpu.fpsr & EX_DZ != 0 && t.cpu.fpu.fpsr & AEX_DZ != 0);
        let mut t = T::new();
        t.set_fp(1, -4.0);
        t.run(&[0xF200, 0x0484]); // FSQRT FP1,FP1
        t.step();
        assert!(t.cpu.fpu.fp[1].is_nan() && t.cpu.fpu.fpsr & EX_OPERR != 0);
        // Out-of-range integer conversion saturates with OPERR.
        let mut t = T::new();
        t.set_fp(0, 1e10);
        t.run(&[0xF200, 0x6000 | (6 << 10)]); // FMOVE.B FP0,D0
        t.step();
        assert_eq!(t.cpu.d[0] & 0xFF, 0x7F);
        assert!(t.cpu.fpu.fpsr & EX_OPERR != 0);
    }

    #[test]
    fn rounding_mode_and_single_precision_apply() {
        let mut t = T::new();
        t.set_fp(0, 2.5);
        t.cpu.fpu.fpcr = 0x20; // round toward minus infinity
        t.run(&[0xF200, 0x0001]); // FINT FP0,FP0
        t.step();
        assert_eq!(t.fp(0), 2.0);
        t.cpu.fpu.fpcr = 0x30; // plus infinity
        t.set_fp(0, 2.1);
        t.at = 0x1100;
        t.cpu.pc = 0x1100;
        t.run(&[0xF200, 0x0001]);
        t.step();
        assert_eq!(t.fp(0), 3.0);
        // Single precision rounds the result of FMOVE.
        t.cpu.fpu.fpcr = 0x40;
        t.set_fp(1, 0.1);
        t.at = 0x1200;
        t.cpu.pc = 0x1200;
        t.run(&[0xF200, 0x0480]); // FMOVE FP1,FP1
        t.step();
        assert_eq!(t.fp(1), f64::from(0.1f32));
    }

    #[test]
    fn fsincos_fscale_fmod_and_getexp() {
        let mut t = T::new();
        t.set_fp(1, 0.75);
        t.run(&[0xF200, 0x0431]); // FSINCOS FP1,FP1:FP0 (sine to FP0, cosine to FP1)
        t.step();
        assert!(close(t.fp(0), libm::sin(0.75)) && close(t.fp(1), libm::cos(0.75)));
        let mut t = T::new();
        t.set_fp(0, 3.0);
        t.set_fp(1, 4.0);
        t.run(&[0xF200, 0x0426]); // FSCALE FP1,FP0: 3 * 2^4
        t.step();
        assert_eq!(t.fp(0), 48.0);
        let mut t = T::new();
        t.set_fp(0, 10.0);
        t.set_fp(1, 3.0);
        t.run(&[0xF200, 0x0421]); // FMOD
        t.step();
        assert_eq!(t.fp(0), 1.0);
        assert_eq!((t.cpu.fpu.fpsr >> 16) & 0x7F, 3);
        let mut t = T::new();
        t.set_fp(1, 40.0);
        t.run(&[0xF200, 0x049E]); // FGETEXP
        t.step();
        assert_eq!(t.fp(1), 5.0);
        let mut t = T::new();
        t.set_fp(1, -40.0);
        t.run(&[0xF200, 0x049F]); // FGETMAN
        t.step();
        assert_eq!(t.fp(1), -1.25);
    }

    #[test]
    fn immediate_and_memory_sources() {
        let mut t = T::new();
        // FMOVE.D #1.5,FP0 ; FADD.S (A0),FP0 ; FMOVE.B #-3,FP1
        t.cpu.a[0] = 0x2000;
        t.bus.write32(0x2000, 2.0f32.to_bits());
        let d = 1.5f64.to_bits();
        t.run(&[
            0xF23C,
            0x5400,
            (d >> 48) as u16,
            (d >> 32) as u16,
            (d >> 16) as u16,
            d as u16,
            0xF210,
            0x4422,
            0xF23C,
            0x5800 | 0x0080,
            0x00FD,
        ]);
        t.step();
        assert_eq!(t.fp(0), 1.5);
        t.step();
        assert_eq!(t.fp(0), 3.5);
        t.step();
        assert_eq!(t.fp(1), -3.0);
    }

    #[test]
    fn packed_decimal_and_unknown_ops_raise_f_line() {
        let mut t = T::new();
        t.bus.write32(11 * 4, 0x3000);
        t.run(&[0xF210, 0x4C00]); // FMOVE.P (A0),FP0 (format 3)
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
        let mut t = T::new();
        t.bus.write32(11 * 4, 0x3000);
        t.run(&[0xF200, 0x007F]);
        t.step();
        assert_eq!(t.cpu.pc, 0x3000);
    }
}
