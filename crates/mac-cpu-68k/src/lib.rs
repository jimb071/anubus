//! Standalone Motorola 68000 core. `no_std`, no allocation.
//!
//! Status: the full 68000 instruction set, exceptions (including address
//! errors) and per-instruction timing; passes the SingleStepTests/m68000
//! suite. Interrupt delivery, trace, and bus errors are not implemented yet.
#![no_std]

#[cfg(test)]
extern crate std;

pub mod bus;
pub mod cpu;
mod cpu040;
pub mod ea;
mod exec;
mod ext020;
pub mod fpu;
pub mod mmu;
pub mod mmu040;
pub mod regs;
#[cfg(test)]
mod tests040;

pub use bus::Bus;
pub use cpu::{Cpu, Exception, Variant};
pub use ea::Ea;
pub use regs::Size;
