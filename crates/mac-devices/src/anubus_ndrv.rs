//! The Anubus Virtual Display's Mac OS driver, the part that runs here.
//!
//! The card's ROM gives the Mac OS a native video driver whose routines
//! are one loop around an instruction that calls the emulator
//! ([`crate::anubus_rom`]). The machine's bus brings each call to
//! [`AnubusGfx::guest_call`] with the processor's registers and a way to
//! read and write the caller's memory; what a video driver answers to the
//! Device Manager and the Display Manager ([`AnubusGfx::driver_io`]) is
//! written here, against the card's model directly.
//!
//! Display modes are the card's mode list, numbered from 1; depth modes are
//! `128` (8-bit indexed), `129` (16-bit, RGB555) and `130` (32-bit). A size
//! is offered at the depths whose frame fits the card's memory and whose
//! row is under `0x4000` bytes: QuickDraw keeps the top two bits of a
//! `rowBytes` for itself, so 5120 pixels stop at 16 bits.
//!
//! Vertical blanking: at `kInitializeCommand` the driver makes a blanking
//! service (`VSLNewInterruptService`), finds its interrupt in the node's
//! `driver-ist` property and installs the ROM's handler there
//! (`GetInterruptFunctions`, `InstallInterruptFunctions`, then the
//! enabler). The card interrupts once a frame while the driver is open and
//! `cscSetInterrupt` has not turned it off; the handler acknowledges it
//! and calls `VSLDoInterruptService`, which runs the Mac OS's blanking
//! tasks for this screen (the pointer's among them, when this is the main
//! screen).
//!
//! Not done: the hardware cursor (the Mac OS draws its own); gamma (one
//! linear table); taking the handler out again at `kFinalizeCommand` (the
//! card's interrupt is turned off instead).

use crate::anubus_gfx::{AnubusGfx, Mode, PixelFormat};
use crate::anubus_rom::{data, frame, import};

/// What a [`crate::anubus_rom::CALL`] answers.
enum Next {
    /// Return this from the routine.
    Return(u32),
    /// Call the routine whose transition vector is at this address with
    /// these arguments, then come back at this step.
    Call(u32, Vec<u32>, u32),
}

/// `kImmediateIOCommandKind`: the result is returned, not handed to
/// `IOCommandIsComplete`.
const IMMEDIATE: u32 = 4;
/// `kVBLInterruptServiceType`.
const VBL_SERVICE: u32 = u32::from_be_bytes(*b"vbl ");
/// The steps of `DoDriverIO` after the command itself: the blanking
/// service's set-up (after `kInitializeCommand`), completion, return.
mod step {
    pub const START: u32 = 0;
    pub const SERVICE_MADE: u32 = 1;
    pub const IST_READ: u32 = 2;
    pub const FUNCTIONS_READ: u32 = 3;
    pub const HANDLER_INSTALLED: u32 = 4;
    pub const COMPLETE: u32 = 6;
    pub const RETURN: u32 = 7;
}

/// The caller's memory, by logical address, big-endian.
pub trait GuestMem {
    fn read8(&mut self, ea: u32) -> u8;
    fn write8(&mut self, ea: u32, v: u8);

    fn read16(&mut self, ea: u32) -> u16 {
        u16::from(self.read8(ea)) << 8 | u16::from(self.read8(ea.wrapping_add(1)))
    }
    fn read32(&mut self, ea: u32) -> u32 {
        u32::from(self.read16(ea)) << 16 | u32::from(self.read16(ea.wrapping_add(2)))
    }
    fn write16(&mut self, ea: u32, v: u16) {
        self.write8(ea, (v >> 8) as u8);
        self.write8(ea.wrapping_add(1), v as u8);
    }
    fn write32(&mut self, ea: u32, v: u32) {
        self.write16(ea, (v >> 16) as u16);
        self.write16(ea.wrapping_add(2), v as u16);
    }
}

/// Guest RAM behind a translation: `translate(ram, ea, write)` gives the
/// index in `ram` of the byte at logical `ea`, or `None` (not mapped, not
/// RAM), where a read gives 0 and a write is dropped. It keeps the
/// physical ranges it wrote, for the processor's instruction cache.
pub struct TranslatedRam<'a, F: FnMut(&[u8], u32, bool) -> Option<usize>> {
    ram: &'a mut [u8],
    translate: F,
    wrote: Vec<(u32, u32)>,
}

impl<'a, F: FnMut(&[u8], u32, bool) -> Option<usize>> TranslatedRam<'a, F> {
    pub fn new(ram: &'a mut [u8], translate: F) -> Self {
        TranslatedRam {
            ram,
            translate,
            wrote: Vec::new(),
        }
    }

    /// The (start, end) ranges written, neighbours joined.
    pub fn into_writes(self) -> Vec<(u32, u32)> {
        self.wrote
    }
}

impl<F: FnMut(&[u8], u32, bool) -> Option<usize>> GuestMem for TranslatedRam<'_, F> {
    fn read8(&mut self, ea: u32) -> u8 {
        (self.translate)(self.ram, ea, false).map_or(0, |i| self.ram[i])
    }

    fn write8(&mut self, ea: u32, v: u8) {
        let Some(i) = (self.translate)(self.ram, ea, true) else {
            return;
        };
        self.ram[i] = v;
        let pa = i as u32;
        match self.wrote.last_mut() {
            Some(last) if last.1 == pa => last.1 = pa + 1,
            _ => self.wrote.push((pa, pa + 1)),
        }
    }
}

pub const NO_ERR: i16 = 0;
pub const CONTROL_ERR: i16 = -17;
pub const STATUS_ERR: i16 = -18;
pub const READ_ERR: i16 = -19;
pub const WRIT_ERR: i16 = -20;
pub const PARAM_ERR: i16 = -50;

/// `IOCommandCode`.
pub mod command {
    pub const OPEN: u32 = 0;
    pub const CLOSE: u32 = 1;
    pub const READ: u32 = 2;
    pub const WRITE: u32 = 3;
    pub const CONTROL: u32 = 4;
    pub const STATUS: u32 = 5;
    pub const KILL_IO: u32 = 6;
    pub const INITIALIZE: u32 = 7;
    pub const FINALIZE: u32 = 8;
    pub const REPLACE: u32 = 9;
    pub const SUPERSEDED: u32 = 10;
}

/// Control and status codes (`Video.h`).
pub mod csc {
    pub const SET_MODE: u16 = 2;
    pub const SET_ENTRIES: u16 = 3;
    pub const SET_GAMMA: u16 = 4;
    pub const GRAY_PAGE: u16 = 5;
    pub const SET_GRAY: u16 = 6;
    pub const SET_INTERRUPT: u16 = 7;
    pub const DIRECT_SET_ENTRIES: u16 = 8;
    pub const SET_DEFAULT_MODE: u16 = 9;
    pub const SWITCH_MODE: u16 = 10;
    pub const SET_SYNC: u16 = 11;
    pub const SAVE_PREFERRED_CONFIGURATION: u16 = 16;
    pub const SET_POWER_STATE: u16 = 25;

    pub const GET_MODE: u16 = 2;
    pub const GET_ENTRIES: u16 = 3;
    pub const GET_PAGES: u16 = 4;
    pub const GET_BASE_ADDR: u16 = 5;
    pub const GET_GRAY: u16 = 6;
    pub const GET_INTERRUPT: u16 = 7;
    pub const GET_GAMMA: u16 = 8;
    pub const GET_CUR_MODE: u16 = 10;
    pub const GET_SYNC: u16 = 11;
    pub const GET_CONNECTION: u16 = 12;
    pub const GET_MODE_TIMING: u16 = 13;
    pub const GET_MODE_BASE_ADDRESS: u16 = 14;
    pub const GET_PREFERRED_CONFIGURATION: u16 = 16;
    pub const GET_NEXT_RESOLUTION: u16 = 17;
    pub const GET_VIDEO_PARAMETERS: u16 = 18;
    pub const SUPPORTS_HARDWARE_CURSOR: u16 = 22;
}

/// The first depth mode (`kDepthMode1`): 8 bits.
pub const DEPTH_MODE_1: u16 = 128;
/// `kDisplayModeIDFindFirstResolution`, `kDisplayModeIDNoMoreResolutions`.
pub const FIND_FIRST: u32 = 0xFFFF_FFFE;
pub const NO_MORE: u32 = 0xFFFF_FFFD;
/// `kDisplayModeIDCurrent`.
pub const CURRENT: u32 = 0;
/// `kVGAConnect`.
pub const VGA_CONNECT: u16 = 10;
/// `timingApple_FixedRateLCD`: one timing for every mode.
pub const TIMING: u32 = 42;
/// QuickDraw's limit on a row's bytes.
pub const MAX_ROW_BYTES: u32 = 0x4000;

/// What the driver keeps between calls.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DriverState {
    pub open: bool,
    /// `cscSetGray`: colours are set as their luminance.
    pub gray: bool,
    /// `cscSetInterrupt`'s flag as given: 0 enabled, 1 disabled.
    pub interrupts_off: bool,
    /// `cscSavePreferredConfiguration`: display mode and depth mode.
    pub preferred: Option<(u32, u16)>,
    /// The interrupt handler is installed in the Mac OS (the blanking
    /// service's set-up ran to its end).
    pub handler: bool,
    /// How far that set-up got and the Mac OS's error where it stopped:
    /// diagnostics.
    pub setup: (u32, u32),
    /// Blanking interrupts the handler passed to the Mac OS: diagnostics.
    #[serde(skip)]
    pub blanks: u64,
    /// Calls so far, and the last of them as (command, csCode, result):
    /// diagnostics, at most 4096.
    #[serde(skip)]
    pub calls: u64,
    #[serde(skip)]
    pub trace: Vec<(u32, u16, i16)>,
}

fn format_of(depth: u16) -> Option<PixelFormat> {
    PixelFormat::from_code(u32::from(depth.checked_sub(DEPTH_MODE_1)?))
}

fn depth_of(format: PixelFormat) -> u16 {
    DEPTH_MODE_1 + format.code() as u16
}

impl AnubusGfx {
    /// The size of display mode `id` (1 is the first of the mode list).
    pub fn display_mode(&self, id: u32) -> Option<(u32, u32)> {
        self.modes().get(id.checked_sub(1)? as usize).copied()
    }

    /// The display mode whose size is shown now (a custom size set through
    /// the registers is none of them: the first then).
    pub fn display_mode_id(&self) -> u32 {
        let m = self.mode();
        self.modes()
            .iter()
            .position(|&s| s == (m.width, m.height))
            .map_or(1, |i| i as u32 + 1)
    }

    /// The deepest depth mode the Mac OS is offered at a size.
    /// Have the driver open at a size, in the deepest format the Mac OS
    /// is offered there: the size is added to the mode list if it is new,
    /// and becomes the saved configuration (the default mode, which a Mac
    /// OS with no settings of its own for this display switches to).
    /// False for a size the card does not take.
    pub fn start_at(&mut self, width: u32, height: u32) -> bool {
        if !crate::anubus_gfx::size_ok(width, height) || !self.add_mode(width, height) {
            return false;
        }
        let Some(depth) = self.max_depth(width, height) else {
            return false;
        };
        let at = self.modes().iter().position(|&m| m == (width, height));
        self.driver.preferred = at.map(|i| (i as u32 + 1, depth));
        at.is_some()
    }

    pub fn max_depth(&self, width: u32, height: u32) -> Option<u16> {
        PixelFormat::ALL
            .iter()
            .rev()
            .find(|&&format| self.offered(width, height, format))
            .map(|&f| depth_of(f))
    }

    fn offered(&self, width: u32, height: u32, format: PixelFormat) -> bool {
        let m = Mode {
            width,
            height,
            format,
        };
        m.fits(self.vram.len()) && m.stride() < MAX_ROW_BYTES
    }

    /// The mode a display mode and depth mode name, if it is offered.
    fn offered_mode(&self, id: u32, depth: u16) -> Option<Mode> {
        let (width, height) = self.display_mode(id)?;
        let format = format_of(depth)?;
        self.offered(width, height, format).then_some(Mode {
            width,
            height,
            format,
        })
    }

    /// The frame buffer's address as the Mac OS uses it: the PCI window,
    /// which it maps where it is.
    fn base(&self) -> u32 {
        self.frame_base().unwrap_or(0)
    }

    /// `DoDriverIO`: command `code` with its `contents` (a parameter block
    /// for Control and Status), `toc` the driver's data section. The
    /// result is an `OSErr`.
    pub fn driver_io(&mut self, mem: &mut dyn GuestMem, contents: u32, code: u32, toc: u32) -> i16 {
        let result = self.command(mem, contents, code, toc);
        // The card interrupts while the driver is open, its handler is
        // installed and the Mac OS has not turned the interrupt off.
        let d = &self.driver;
        let on = d.open && d.handler && !d.interrupts_off;
        self.set_vbl_enabled(on);
        result
    }

    /// One [`crate::anubus_rom::CALL`] from the driver's routines: `r` are
    /// the processor's general registers, read for the stack pointer, the
    /// TOC and a called routine's result, and written with what the loop
    /// does next.
    pub fn guest_call(&mut self, mem: &mut dyn GuestMem, r: &mut [u32; 32]) {
        let (sp, toc) = (r[1], r[2]);
        let at = mem.read32(sp.wrapping_add(frame::STEP));
        let next = if mem.read32(sp.wrapping_add(frame::ROUTINE)) == 0 {
            self.io_step(mem, sp, toc, at, r[3])
        } else {
            self.interrupt_step(mem, toc, at)
        };
        match next {
            Next::Return(v) => {
                r[3] = v;
                r[12] = 0;
            }
            Next::Call(routine, args, then) => {
                mem.write32(sp.wrapping_add(frame::STEP), then);
                r[3..3 + args.len()].copy_from_slice(&args);
                r[12] = routine;
            }
        }
    }

    /// `DoDriverIO`, from step `at`; `ret` is what the routine called last
    /// returned.
    fn io_step(&mut self, mem: &mut dyn GuestMem, sp: u32, toc: u32, at: u32, ret: u32) -> Next {
        let args = sp.wrapping_add(frame::ARGS);
        let id = mem.read32(args + 4);
        let contents = mem.read32(args + 8);
        let code = mem.read32(args + 12);
        let kind = mem.read32(args + 16);
        // An imported routine: the pointer the loader put in the data
        // section.
        let routine =
            |mem: &mut dyn GuestMem, name: &str| mem.read32(toc.wrapping_add(import(name)));
        let d = |o: u32| toc.wrapping_add(o);
        let member = |mem: &mut dyn GuestMem| {
            [
                mem.read32(d(data::IST)),
                mem.read32(d(data::IST + 4)),
                mem.read32(d(data::REF_CON)),
            ]
        };
        let mut at = at;
        loop {
            // A step of the set-up that failed ends it: the driver works
            // without a blanking service.
            if (step::SERVICE_MADE..=step::HANDLER_INSTALLED).contains(&at) {
                self.driver.setup = (at, ret);
                if ret != 0 {
                    at = step::COMPLETE;
                }
            }
            match at {
                step::START => {
                    let result = self.driver_io(mem, contents, code, toc);
                    // The result waits in the frame, where the address
                    // space's identifier was.
                    mem.write32(args, result as i32 as u32);
                    let begins = matches!(code, command::INITIALIZE | command::REPLACE);
                    let new_service = routine(mem, "VSLNewInterruptService");
                    if !begins || result != NO_ERR || new_service == 0 {
                        at = step::COMPLETE;
                        continue;
                    }
                    // A DriverInitInfo: refNum, then the device's entry.
                    for i in 0..16 {
                        let b = mem.read8(contents.wrapping_add(2 + i));
                        mem.write8(d(data::ENTRY + i), b);
                    }
                    for (i, b) in b"driver-ist\0".iter().enumerate() {
                        mem.write8(d(data::IST_NAME + i as u32), *b);
                    }
                    self.driver.handler = false;
                    return Next::Call(
                        new_service,
                        vec![d(data::ENTRY), VBL_SERVICE, d(data::SERVICE)],
                        step::SERVICE_MADE,
                    );
                }
                step::SERVICE_MADE => {
                    mem.write32(d(data::IST_SIZE), data::IST_SIZE - data::IST);
                    return Next::Call(
                        routine(mem, "RegistryPropertyGet"),
                        vec![
                            d(data::ENTRY),
                            d(data::IST_NAME),
                            d(data::IST),
                            d(data::IST_SIZE),
                        ],
                        step::IST_READ,
                    );
                }
                step::IST_READ => {
                    let m = member(mem);
                    return Next::Call(
                        routine(mem, "GetInterruptFunctions"),
                        vec![
                            m[0],
                            m[1],
                            d(data::REF_CON),
                            d(data::OLD_HANDLER),
                            d(data::ENABLER),
                            d(data::DISABLER),
                        ],
                        step::FUNCTIONS_READ,
                    );
                }
                step::FUNCTIONS_READ => {
                    // The handler; the enabler and disabler stay (null).
                    let m = member(mem);
                    return Next::Call(
                        routine(mem, "InstallInterruptFunctions"),
                        vec![m[0], m[1], m[2], d(data::TVECTOR_ISR), 0, 0],
                        step::HANDLER_INSTALLED,
                    );
                }
                step::HANDLER_INSTALLED => {
                    self.driver.handler = true;
                    let enabler = mem.read32(d(data::ENABLER));
                    if enabler == 0 {
                        at = step::COMPLETE;
                        continue;
                    }
                    return Next::Call(enabler, member(mem).to_vec(), step::COMPLETE);
                }
                step::COMPLETE => {
                    let result = mem.read32(args);
                    if kind & IMMEDIATE != 0 {
                        return Next::Return(result);
                    }
                    return Next::Call(
                        routine(mem, "IOCommandIsComplete"),
                        vec![id, result],
                        step::RETURN,
                    );
                }
                _ => return Next::Return(mem.read32(args)),
            }
        }
    }

    /// The interrupt handler, from step `at`: a pending blank is
    /// acknowledged and handed to the Mac OS's blanking service. It
    /// returns `kIsrIsComplete` (0).
    fn interrupt_step(&mut self, mem: &mut dyn GuestMem, toc: u32, at: u32) -> Next {
        if at != 0 || !self.irq_pending() {
            return Next::Return(0);
        }
        self.vbl_ack();
        let service = mem.read32(toc.wrapping_add(data::SERVICE));
        let run = mem.read32(toc.wrapping_add(import("VSLDoInterruptService")));
        if run == 0 {
            return Next::Return(0);
        }
        self.driver.blanks += 1;
        Next::Call(run, vec![service], 1)
    }

    fn command(&mut self, mem: &mut dyn GuestMem, contents: u32, code: u32, toc: u32) -> i16 {
        let mut cs = 0;
        let result = match code {
            command::INITIALIZE | command::REPLACE => NO_ERR,
            command::FINALIZE | command::SUPERSEDED | command::KILL_IO => NO_ERR,
            command::OPEN => {
                // The configuration saved last, or the start-up mode.
                let mode = self
                    .driver
                    .preferred
                    .and_then(|(id, depth)| self.offered_mode(id, depth))
                    .unwrap_or(crate::anubus_gfx::START);
                self.set_mode(mode);
                self.set_enabled(true);
                self.driver.open = true;
                NO_ERR
            }
            command::CLOSE => {
                self.set_enabled(false);
                self.driver.open = false;
                NO_ERR
            }
            command::CONTROL | command::STATUS => {
                // A CntrlParam: csCode at 26, csParam at 28 holding a
                // pointer to the call's record.
                cs = mem.read16(contents.wrapping_add(26));
                let p = mem.read32(contents.wrapping_add(28));
                if code == command::CONTROL {
                    self.control(mem, cs, p)
                } else {
                    self.status(mem, cs, p, toc)
                }
            }
            command::READ => READ_ERR,
            command::WRITE => WRIT_ERR,
            _ => PARAM_ERR,
        };
        self.driver.calls += 1;
        if self.driver.trace.len() < 4096 {
            self.driver.trace.push((code, cs, result));
        }
        result
    }

    fn control(&mut self, mem: &mut dyn GuestMem, cs: u16, p: u32) -> i16 {
        match cs {
            csc::SET_MODE => {
                // VDPageInfo: csMode, csData, csPage, csBaseAddr.
                let depth = mem.read16(p);
                let page = mem.read16(p + 6);
                let Some(mode) = self.offered_mode(self.display_mode_id(), depth) else {
                    return CONTROL_ERR;
                };
                if page != 0 {
                    return CONTROL_ERR;
                }
                self.set_mode(mode);
                mem.write32(p + 8, self.base());
                NO_ERR
            }
            csc::SWITCH_MODE => {
                // VDSwitchInfoRec: csMode, csData (the display mode),
                // csPage, csBaseAddr.
                let depth = mem.read16(p);
                let id = mem.read32(p + 2);
                let page = mem.read16(p + 6);
                let Some(mode) = self.offered_mode(id, depth) else {
                    return PARAM_ERR;
                };
                if page != 0 {
                    return PARAM_ERR;
                }
                self.set_mode(mode);
                mem.write32(p + 8, self.base());
                NO_ERR
            }
            csc::SET_ENTRIES | csc::DIRECT_SET_ENTRIES => {
                let direct = self.mode().format != PixelFormat::Clut8;
                // SetEntries is for indexed modes, DirectSetEntries for
                // direct ones (where it has nothing to set here: the
                // pixels are the colours).
                if direct != (cs == csc::DIRECT_SET_ENTRIES) {
                    return CONTROL_ERR;
                }
                // VDSetEntryRecord: csTable, csStart, csCount (less one).
                let table = mem.read32(p);
                let start = mem.read16(p + 4) as i16;
                let count = mem.read16(p + 6);
                if table == 0 || count > 255 || !(-1..=255).contains(&start) {
                    return PARAM_ERR;
                }
                for i in 0..=u32::from(count) {
                    // A ColorSpec: value, then red, green, blue words.
                    let spec = table + 8 * i;
                    let index = if start == -1 {
                        u32::from(mem.read16(spec))
                    } else {
                        start as u32 + i
                    };
                    if index > 255 {
                        return PARAM_ERR;
                    }
                    let c = |o: u32, mem: &mut dyn GuestMem| u32::from(mem.read16(spec + o) >> 8);
                    let (r, g, b) = (c(2, mem), c(4, mem), c(6, mem));
                    let rgb = if self.driver.gray {
                        // The luminance QuickDraw uses: 30, 59 and 11 %.
                        let y = (r * 30 + g * 59 + b * 11) / 100;
                        y << 16 | y << 8 | y
                    } else {
                        r << 16 | g << 8 | b
                    };
                    if !direct {
                        self.set_palette(index as u8, rgb);
                    }
                }
                NO_ERR
            }
            csc::SET_GAMMA => NO_ERR,
            csc::GRAY_PAGE => {
                if mem.read16(p + 6) != 0 {
                    return PARAM_ERR;
                }
                self.gray_page();
                NO_ERR
            }
            csc::SET_GRAY => {
                // Only an indexed mode can be made grey; a direct one
                // answers that it is not.
                if self.mode().format == PixelFormat::Clut8 {
                    self.driver.gray = mem.read8(p) != 0;
                } else {
                    self.driver.gray = false;
                    mem.write8(p, 0);
                }
                NO_ERR
            }
            csc::SET_INTERRUPT => {
                self.driver.interrupts_off = mem.read8(p) != 0;
                NO_ERR
            }
            csc::SET_DEFAULT_MODE | csc::SET_SYNC | csc::SET_POWER_STATE => NO_ERR,
            csc::SAVE_PREFERRED_CONFIGURATION => {
                let depth = mem.read16(p);
                let id = mem.read32(p + 2);
                if self.offered_mode(id, depth).is_none() {
                    return PARAM_ERR;
                }
                self.driver.preferred = Some((id, depth));
                NO_ERR
            }
            _ => CONTROL_ERR,
        }
    }

    fn status(&mut self, mem: &mut dyn GuestMem, cs: u16, p: u32, toc: u32) -> i16 {
        let cur = self.mode();
        match cs {
            csc::GET_MODE => {
                mem.write16(p, depth_of(cur.format));
                mem.write32(p + 2, 0);
                mem.write16(p + 6, 0);
                mem.write32(p + 8, self.base());
                NO_ERR
            }
            csc::GET_CUR_MODE => {
                mem.write16(p, depth_of(cur.format));
                mem.write32(p + 2, self.display_mode_id());
                mem.write16(p + 6, 0);
                mem.write32(p + 8, self.base());
                NO_ERR
            }
            csc::GET_PREFERRED_CONFIGURATION => {
                let (id, depth) = self
                    .driver
                    .preferred
                    .unwrap_or((self.display_mode_id(), depth_of(cur.format)));
                mem.write16(p, depth);
                mem.write32(p + 2, id);
                NO_ERR
            }
            csc::GET_ENTRIES => {
                let table = mem.read32(p);
                let start = mem.read16(p + 4) as i16;
                let count = mem.read16(p + 6);
                if table == 0 || count > 255 || !(-1..=255).contains(&start) {
                    return PARAM_ERR;
                }
                for i in 0..=u32::from(count) {
                    let spec = table + 8 * i;
                    let index = if start == -1 {
                        u32::from(mem.read16(spec))
                    } else {
                        start as u32 + i
                    };
                    if index > 255 {
                        return PARAM_ERR;
                    }
                    let rgb = self.palette(index as u8);
                    for (o, sh) in [(2, 16), (4, 8), (6, 0)] {
                        mem.write16(spec + o, ((rgb >> sh & 0xFF) * 0x101) as u16);
                    }
                }
                NO_ERR
            }
            csc::GET_PAGES => {
                if format_of(mem.read16(p)).is_none() {
                    return PARAM_ERR;
                }
                mem.write16(p + 6, 1);
                NO_ERR
            }
            csc::GET_BASE_ADDR => {
                if mem.read16(p + 6) != 0 {
                    return PARAM_ERR;
                }
                mem.write32(p + 8, self.base());
                NO_ERR
            }
            csc::GET_GRAY => {
                mem.write8(p, u8::from(self.driver.gray));
                NO_ERR
            }
            csc::GET_INTERRUPT => {
                mem.write8(p, u8::from(self.driver.interrupts_off));
                NO_ERR
            }
            csc::GET_GAMMA => {
                mem.write32(p, toc.wrapping_add(crate::anubus_rom::data::GAMMA));
                NO_ERR
            }
            csc::GET_SYNC => {
                mem.write8(p, 0);
                mem.write8(p + 1, 0);
                NO_ERR
            }
            csc::GET_CONNECTION => {
                // VDDisplayConnectInfoRec: csDisplayType, the tagged type
                // and data, csConnectFlags (all modes valid and safe),
                // csDisplayComponent, csConnectReserved.
                mem.write16(p, VGA_CONNECT);
                mem.write16(p + 2, 0);
                mem.write32(p + 4, 3);
                mem.write32(p + 8, 0);
                mem.write32(p + 12, 0);
                NO_ERR
            }
            csc::GET_MODE_TIMING => {
                // VDTimingInfoRec: csTimingMode, csTimingReserved,
                // csTimingFormat ('decl'), csTimingData, csTimingFlags
                // (valid, safe; default for the size the driver opens at:
                // a Mac OS that has no settings of its own for this
                // display switches to the default one).
                let id = mem.read32(p);
                if self.display_mode(id).is_none() {
                    return PARAM_ERR;
                }
                mem.write32(p + 8, u32::from_be_bytes(*b"decl"));
                mem.write32(p + 12, TIMING);
                let default = self.driver.preferred.map_or(1, |(id, _)| id);
                mem.write32(p + 16, if id == default { 7 } else { 3 });
                NO_ERR
            }
            csc::GET_MODE_BASE_ADDRESS => {
                mem.write32(p + 4, self.base());
                mem.write32(p + 10, self.base());
                NO_ERR
            }
            csc::GET_NEXT_RESOLUTION => {
                // VDResolutionInfoRec: csPreviousDisplayModeID in;
                // csDisplayModeID, csHorizontalPixels, csVerticalLines,
                // csRefreshRate (fixed point), csMaxDepthMode out.
                let id = match mem.read32(p) {
                    CURRENT => self.display_mode_id(),
                    FIND_FIRST => 1,
                    prev if self.display_mode(prev).is_some() => prev + 1,
                    _ => return PARAM_ERR,
                };
                // A size the Mac OS cannot be offered at any depth is
                // passed over.
                let next = (id..=self.modes().len() as u32).find_map(|i| {
                    let (w, h) = self.display_mode(i)?;
                    Some((i, w, h, self.max_depth(w, h)?))
                });
                let Some((id, w, h, depth)) = next else {
                    mem.write32(p + 4, NO_MORE);
                    return NO_ERR;
                };
                mem.write32(p + 4, id);
                mem.write32(p + 8, w);
                mem.write32(p + 12, h);
                mem.write32(p + 16, 60 << 16);
                mem.write16(p + 20, depth);
                mem.write32(p + 22, 0);
                NO_ERR
            }
            csc::GET_VIDEO_PARAMETERS => {
                // VDVideoParametersInfoRec: csDisplayModeID, csDepthMode,
                // csVPBlockPtr in; the VPBlock, csPageCount, csDeviceType
                // out.
                let id = mem.read32(p);
                let depth = mem.read16(p + 4);
                let vp = mem.read32(p + 6);
                let Some(mode) = self.offered_mode(id, depth) else {
                    return PARAM_ERR;
                };
                let indexed = mode.format == PixelFormat::Clut8;
                mem.write32(vp, 0); // vpBaseOffset
                mem.write16(vp + 4, mode.stride() as u16); // vpRowBytes
                mem.write16(vp + 6, 0); // vpBounds: top, left, bottom, right
                mem.write16(vp + 8, 0);
                mem.write16(vp + 10, mode.height as u16);
                mem.write16(vp + 12, mode.width as u16);
                mem.write16(vp + 14, 0); // vpVersion
                mem.write16(vp + 16, 0); // vpPackType
                mem.write32(vp + 18, 0); // vpPackSize
                mem.write32(vp + 22, 72 << 16); // vpHRes
                mem.write32(vp + 26, 72 << 16); // vpVRes
                mem.write16(vp + 30, if indexed { 0 } else { 16 }); // vpPixelType
                mem.write16(vp + 32, mode.format.bits() as u16); // vpPixelSize
                mem.write16(vp + 34, if indexed { 1 } else { 3 }); // vpCmpCount
                let cmp = match mode.format {
                    PixelFormat::Clut8 | PixelFormat::Xrgb8888 => 8,
                    PixelFormat::Rgb555 => 5,
                };
                mem.write16(vp + 36, cmp); // vpCmpSize
                mem.write32(vp + 38, 0); // vpPlaneBytes
                mem.write32(p + 10, 1); // csPageCount
                mem.write32(p + 14, if indexed { 0 } else { 2 }); // clutType, directType
                NO_ERR
            }
            csc::SUPPORTS_HARDWARE_CURSOR => {
                mem.write32(p, 0);
                NO_ERR
            }
            _ => STATUS_ERR,
        }
    }

    /// `cscGrayPage`: the frame filled with the desktop's 50 % grey: in an
    /// indexed mode the first and last colours in a checkerboard, as the
    /// Mac OS expects before it sets its own.
    fn gray_page(&mut self) {
        let m = self.mode();
        let stride = m.stride() as usize;
        self.touched(0, stride * m.height as usize);
        for y in 0..m.height as usize {
            let row = &mut self.vram[y * stride..y * stride + stride];
            match m.format {
                PixelFormat::Clut8 => {
                    for (x, b) in row.iter_mut().enumerate() {
                        *b = if (x + y) & 1 == 0 { 0x00 } else { 0xFF };
                    }
                }
                PixelFormat::Rgb555 => {
                    for p in row.as_chunks_mut::<2>().0 {
                        *p = [0x42, 0x10];
                    }
                }
                PixelFormat::Xrgb8888 => {
                    for p in row.as_chunks_mut::<4>().0 {
                        *p = [0, 0x80, 0x80, 0x80];
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::PciCard;

    /// Guest memory as a flat buffer at address 0.
    struct Mem(Vec<u8>);

    impl GuestMem for Mem {
        fn read8(&mut self, ea: u32) -> u8 {
            self.0[ea as usize]
        }
        fn write8(&mut self, ea: u32, v: u8) {
            self.0[ea as usize] = v;
        }
    }

    const PB: u32 = 0x100;
    const REC: u32 = 0x200;
    const VP: u32 = 0x300;
    const TOC: u32 = 0x0080_0000;
    const BASE: u32 = 0x8400_0000;

    fn card() -> AnubusGfx {
        let mut c = AnubusGfx::new();
        // The firmware assigns the frame buffer's window.
        c.config_mut().write(0x10, BASE);
        assert_eq!(c.frame_base(), Some(BASE));
        c
    }

    fn call(c: &mut AnubusGfx, m: &mut Mem, code: u32, cs: u16) -> i16 {
        m.write16(PB + 26, cs);
        m.write32(PB + 28, REC);
        c.driver_io(m, PB, code, TOC)
    }

    fn status(c: &mut AnubusGfx, m: &mut Mem, cs: u16) -> i16 {
        call(c, m, command::STATUS, cs)
    }

    fn control(c: &mut AnubusGfx, m: &mut Mem, cs: u16) -> i16 {
        call(c, m, command::CONTROL, cs)
    }

    fn opened() -> (AnubusGfx, Mem) {
        let mut c = card();
        let mut m = Mem(vec![0; 0x1000]);
        assert_eq!(c.driver_io(&mut m, 0, command::INITIALIZE, TOC), NO_ERR);
        assert!(!c.enabled());
        assert_eq!(c.driver_io(&mut m, PB, command::OPEN, TOC), NO_ERR);
        assert!(c.enabled() && c.driver.open);
        (c, m)
    }

    #[test]
    fn open_shows_640_by_480_in_256_colours_and_close_blanks() {
        let (mut c, mut m) = opened();
        assert_eq!(c.mode(), crate::anubus_gfx::START);
        assert_eq!(status(&mut c, &mut m, csc::GET_CUR_MODE), NO_ERR);
        assert_eq!(m.read16(REC), 128);
        assert_eq!(m.read32(REC + 2), 1);
        assert_eq!(m.read32(REC + 8), BASE);
        assert_eq!(c.driver_io(&mut m, PB, command::CLOSE, TOC), NO_ERR);
        assert!(!c.enabled() && !c.driver.open);
        assert_eq!(c.driver_io(&mut m, PB, command::READ, TOC), READ_ERR);
        assert_eq!(c.driver_io(&mut m, PB, command::WRITE, TOC), WRIT_ERR);
        assert_eq!(c.driver_io(&mut m, PB, 99, TOC), PARAM_ERR);
        assert_eq!(c.driver.calls, 7);
        assert_eq!(c.driver.trace[2], (command::STATUS, csc::GET_CUR_MODE, 0));
    }

    #[test]
    fn the_resolutions_are_enumerated_with_their_deepest_depth() {
        let (mut c, mut m) = opened();
        let mut seen = Vec::new();
        let mut prev = FIND_FIRST;
        loop {
            m.write32(REC, prev);
            assert_eq!(status(&mut c, &mut m, csc::GET_NEXT_RESOLUTION), NO_ERR);
            let id = m.read32(REC + 4);
            if id == NO_MORE {
                break;
            }
            assert_eq!(m.read32(REC + 16), 60 << 16, "60 Hz");
            seen.push((
                id,
                m.read32(REC + 8),
                m.read32(REC + 12),
                m.read16(REC + 20),
            ));
            prev = id;
        }
        assert_eq!(
            seen,
            [
                (1, 640, 480, 130),
                (2, 800, 600, 130),
                (3, 1024, 768, 130),
                (4, 1280, 720, 130),
                (5, 1280, 1024, 130),
                (6, 1600, 1200, 130),
                (7, 1920, 1080, 130),
                (8, 2560, 1440, 130),
                (9, 3440, 1440, 130),
                // 5120 pixels of 4 bytes is past QuickDraw's row: 16 bits.
                (10, 5120, 1440, 129),
            ]
        );
        // The current one, and a mode that is none.
        m.write32(REC, CURRENT);
        assert_eq!(status(&mut c, &mut m, csc::GET_NEXT_RESOLUTION), NO_ERR);
        assert_eq!((m.read32(REC + 4), m.read32(REC + 8)), (1, 640));
        m.write32(REC, 77);
        assert_eq!(status(&mut c, &mut m, csc::GET_NEXT_RESOLUTION), PARAM_ERR);
    }

    #[test]
    fn video_parameters_describe_each_depth() {
        let (mut c, mut m) = opened();
        let ask = |c: &mut AnubusGfx, m: &mut Mem, id: u32, depth: u16| {
            m.write32(REC, id);
            m.write16(REC + 4, depth);
            m.write32(REC + 6, VP);
            status(c, m, csc::GET_VIDEO_PARAMETERS)
        };
        // 1920x1080 in 8 bits: indexed, one component of 8.
        assert_eq!(ask(&mut c, &mut m, 7, 128), NO_ERR);
        assert_eq!(m.read16(VP + 4), 1920, "rowBytes");
        assert_eq!((m.read16(VP + 10), m.read16(VP + 12)), (1080, 1920));
        assert_eq!(m.read32(VP + 22), 0x0048_0000, "72 dpi");
        assert_eq!(
            [
                m.read16(VP + 30),
                m.read16(VP + 32),
                m.read16(VP + 34),
                m.read16(VP + 36)
            ],
            [0, 8, 1, 8]
        );
        assert_eq!((m.read32(REC + 10), m.read32(REC + 14)), (1, 0), "clutType");
        // 16 bits: direct, three components of 5.
        assert_eq!(ask(&mut c, &mut m, 7, 129), NO_ERR);
        assert_eq!(m.read16(VP + 4), 3840);
        assert_eq!(
            [
                m.read16(VP + 30),
                m.read16(VP + 32),
                m.read16(VP + 34),
                m.read16(VP + 36)
            ],
            [16, 16, 3, 5]
        );
        assert_eq!(m.read32(REC + 14), 2, "directType");
        // 32 bits: three components of 8.
        assert_eq!(ask(&mut c, &mut m, 7, 130), NO_ERR);
        assert_eq!(m.read16(VP + 4), 7680);
        assert_eq!(
            [
                m.read16(VP + 30),
                m.read16(VP + 32),
                m.read16(VP + 34),
                m.read16(VP + 36)
            ],
            [16, 32, 3, 8]
        );
        // 5120x1440: 16 bits (rowBytes 10240), not 32.
        assert_eq!(ask(&mut c, &mut m, 10, 129), NO_ERR);
        assert_eq!(m.read16(VP + 4), 10240);
        assert_eq!(ask(&mut c, &mut m, 10, 130), PARAM_ERR);
        // No such mode or depth.
        assert_eq!(ask(&mut c, &mut m, 11, 128), PARAM_ERR);
        assert_eq!(ask(&mut c, &mut m, 1, 131), PARAM_ERR);
        assert_eq!(ask(&mut c, &mut m, 1, 127), PARAM_ERR);
    }

    #[test]
    fn switch_mode_changes_size_and_depth_and_set_mode_the_depth() {
        let (mut c, mut m) = opened();
        m.write16(REC, 130);
        m.write32(REC + 2, 6);
        m.write16(REC + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::SWITCH_MODE), NO_ERR);
        assert_eq!(m.read32(REC + 8), BASE);
        assert_eq!(
            c.mode(),
            Mode {
                width: 1600,
                height: 1200,
                format: PixelFormat::Xrgb8888
            }
        );
        assert_eq!(status(&mut c, &mut m, csc::GET_CUR_MODE), NO_ERR);
        assert_eq!((m.read16(REC), m.read32(REC + 2)), (130, 6));
        // SetMode keeps the size.
        m.write16(REC, 129);
        m.write16(REC + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::SET_MODE), NO_ERR);
        assert_eq!(c.mode().format, PixelFormat::Rgb555);
        assert_eq!((c.mode().width, c.mode().height), (1600, 1200));
        assert_eq!(status(&mut c, &mut m, csc::GET_MODE), NO_ERR);
        assert_eq!((m.read16(REC), m.read32(REC + 8)), (129, BASE));
        // What is not offered is refused and changes nothing.
        m.write16(REC, 130);
        m.write32(REC + 2, 10);
        assert_eq!(control(&mut c, &mut m, csc::SWITCH_MODE), PARAM_ERR);
        m.write32(REC + 2, 0);
        assert_eq!(control(&mut c, &mut m, csc::SWITCH_MODE), PARAM_ERR);
        m.write16(REC, 140);
        assert_eq!(control(&mut c, &mut m, csc::SET_MODE), CONTROL_ERR);
        m.write16(REC, 128);
        m.write16(REC + 6, 1);
        assert_eq!(
            control(&mut c, &mut m, csc::SET_MODE),
            CONTROL_ERR,
            "page 1"
        );
        assert_eq!(c.mode().format, PixelFormat::Rgb555);
        // The mode saved is the one the next Open shows.
        m.write16(REC, 129);
        m.write32(REC + 2, 3);
        assert_eq!(
            control(&mut c, &mut m, csc::SAVE_PREFERRED_CONFIGURATION),
            NO_ERR
        );
        m.write32(REC + 2, 0);
        assert_eq!(
            status(&mut c, &mut m, csc::GET_PREFERRED_CONFIGURATION),
            NO_ERR
        );
        assert_eq!((m.read16(REC), m.read32(REC + 2)), (129, 3));
        c.driver_io(&mut m, PB, command::CLOSE, TOC);
        c.driver_io(&mut m, PB, command::OPEN, TOC);
        assert_eq!(
            (c.mode().width, c.mode().format),
            (1024, PixelFormat::Rgb555)
        );
    }

    #[test]
    fn colours_are_set_and_read_back_in_an_indexed_mode() {
        let (mut c, mut m) = opened();
        const TABLE: u32 = 0x400;
        // Two ColorSpecs: red at index 3, then (by value) blue at 200.
        m.write32(REC, TABLE);
        m.write16(REC + 4, 3);
        m.write16(REC + 6, 0);
        for (o, v) in [(0u32, 0u16), (2, 0xFFFF), (4, 0x1234), (6, 0)] {
            m.write16(TABLE + o, v);
        }
        assert_eq!(control(&mut c, &mut m, csc::SET_ENTRIES), NO_ERR);
        assert_eq!(c.palette(3), 0xFF_1200);
        m.write16(REC + 4, 0xFFFF);
        m.write16(TABLE, 200);
        m.write16(TABLE + 2, 0);
        m.write16(TABLE + 4, 0);
        m.write16(TABLE + 6, 0xFF00);
        assert_eq!(control(&mut c, &mut m, csc::SET_ENTRIES), NO_ERR);
        assert_eq!(c.palette(200), 0x00_00FF);
        // Read back as 16-bit components.
        m.write16(REC + 4, 3);
        assert_eq!(status(&mut c, &mut m, csc::GET_ENTRIES), NO_ERR);
        assert_eq!(
            [
                m.read16(TABLE + 2),
                m.read16(TABLE + 4),
                m.read16(TABLE + 6)
            ],
            [0xFFFF, 0x1212, 0]
        );
        // The direct call is refused in an indexed mode, and the other
        // way round.
        assert_eq!(
            control(&mut c, &mut m, csc::DIRECT_SET_ENTRIES),
            CONTROL_ERR
        );
        // Grey: colours become their luminance.
        m.write8(REC, 1);
        assert_eq!(control(&mut c, &mut m, csc::SET_GRAY), NO_ERR);
        assert_eq!(status(&mut c, &mut m, csc::GET_GRAY), NO_ERR);
        assert_eq!(m.read8(REC), 1);
        m.write32(REC, TABLE);
        m.write16(REC + 4, 9);
        m.write16(REC + 6, 0);
        m.write16(TABLE + 2, 0xFFFF);
        m.write16(TABLE + 4, 0);
        m.write16(TABLE + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::SET_ENTRIES), NO_ERR);
        assert_eq!(c.palette(9), 0x4C_4C4C, "30 % of 255");
        // In a direct mode: SetEntries refused, DirectSetEntries taken,
        // and grey answered as off.
        m.write16(REC, 130);
        m.write32(REC + 2, 1);
        m.write16(REC + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::SWITCH_MODE), NO_ERR);
        m.write32(REC, TABLE);
        m.write16(REC + 4, 9);
        m.write16(REC + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::SET_ENTRIES), CONTROL_ERR);
        assert_eq!(control(&mut c, &mut m, csc::DIRECT_SET_ENTRIES), NO_ERR);
        assert_eq!(
            c.palette(9),
            0x4C_4C4C,
            "the palette is not a direct mode's"
        );
        m.write8(REC, 1);
        assert_eq!(control(&mut c, &mut m, csc::SET_GRAY), NO_ERR);
        assert_eq!(m.read8(REC), 0);
        // A table of none, an index past the end.
        m.write32(REC, 0);
        assert_eq!(control(&mut c, &mut m, csc::DIRECT_SET_ENTRIES), PARAM_ERR);
        m.write32(REC, TABLE);
        m.write16(REC + 4, 255);
        m.write16(REC + 6, 1);
        assert_eq!(control(&mut c, &mut m, csc::DIRECT_SET_ENTRIES), PARAM_ERR);
    }

    #[test]
    fn the_small_answers() {
        let (mut c, mut m) = opened();
        assert_eq!(status(&mut c, &mut m, csc::GET_CONNECTION), NO_ERR);
        assert_eq!((m.read16(REC), m.read32(REC + 4)), (VGA_CONNECT, 3));
        m.write32(REC, 1);
        assert_eq!(status(&mut c, &mut m, csc::GET_MODE_TIMING), NO_ERR);
        assert_eq!(&m.0[(REC + 8) as usize..(REC + 12) as usize], b"decl");
        assert_eq!((m.read32(REC + 12), m.read32(REC + 16)), (42, 7));
        m.write32(REC, 4);
        assert_eq!(status(&mut c, &mut m, csc::GET_MODE_TIMING), NO_ERR);
        assert_eq!(m.read32(REC + 16), 3, "valid and safe");
        m.write32(REC, 40);
        assert_eq!(status(&mut c, &mut m, csc::GET_MODE_TIMING), PARAM_ERR);
        assert_eq!(status(&mut c, &mut m, csc::GET_GAMMA), NO_ERR);
        assert_eq!(m.read32(REC), TOC + data::GAMMA);
        m.write16(REC, 128);
        assert_eq!(status(&mut c, &mut m, csc::GET_PAGES), NO_ERR);
        assert_eq!(m.read16(REC + 6), 1);
        m.write16(REC + 6, 0);
        assert_eq!(status(&mut c, &mut m, csc::GET_BASE_ADDR), NO_ERR);
        assert_eq!(m.read32(REC + 8), BASE);
        m.write8(REC, 1);
        assert_eq!(control(&mut c, &mut m, csc::SET_INTERRUPT), NO_ERR);
        m.write8(REC, 0);
        assert_eq!(status(&mut c, &mut m, csc::GET_INTERRUPT), NO_ERR);
        assert_eq!(m.read8(REC), 1);
        m.write32(REC, 9);
        assert_eq!(
            status(&mut c, &mut m, csc::SUPPORTS_HARDWARE_CURSOR),
            NO_ERR
        );
        assert_eq!(m.read32(REC), 0);
        // What the driver does not do is an error, not a guess.
        assert_eq!(status(&mut c, &mut m, 27), STATUS_ERR, "cscGetDDCBlock");
        assert_eq!(
            control(&mut c, &mut m, 22),
            CONTROL_ERR,
            "cscSetHardwareCursor"
        );
        for cs in [csc::SET_GAMMA, csc::SET_SYNC, csc::SET_POWER_STATE] {
            assert_eq!(control(&mut c, &mut m, cs), NO_ERR);
        }
    }

    #[test]
    fn translated_ram_drops_what_is_not_mapped_and_lists_its_writes() {
        // Logical 0x1000.. is physical 0x10..0x20; nothing else is mapped.
        let mut ram = vec![0u8; 0x40];
        ram[0x10] = 0xAB;
        let mut m = TranslatedRam::new(&mut ram, |ram, ea, _| {
            let i = (ea.checked_sub(0x1000)? + 0x10) as usize;
            (i < 0x20 && i < ram.len()).then_some(i)
        });
        assert_eq!(m.read8(0x1000), 0xAB);
        assert_eq!(m.read8(0x2000), 0, "not mapped");
        m.write32(0x1004, 0x1122_3344);
        m.write8(0x2000, 9);
        m.write16(0x100E, 0xBEEF);
        // The last byte of that word is past the mapping.
        m.write16(0x100F, 0x0102);
        assert_eq!(m.read32(0x1004), 0x1122_3344);
        assert_eq!(m.into_writes(), [(0x14, 0x18), (0x1E, 0x20), (0x1F, 0x20)]);
        assert_eq!(&ram[0x14..0x18], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(&ram[0x1E..0x21], &[0xBE, 0x01, 0]);
    }

    /// The driver's routines as the ROM's loop runs them: a data section
    /// at `DATA` whose import pointers are `ROUTINES` + 16 times the
    /// routine's index, and a stack frame at `SP` as the prologue leaves
    /// it.
    const DATA: u32 = 0x2000;
    const SP: u32 = 0x3000;
    const ROUTINES: u32 = 0x9000_0000;

    fn routine(name: &str) -> u32 {
        ROUTINES + 4 * (import(name) - data::IMPORTS)
    }

    fn loaded() -> (AnubusGfx, Mem) {
        let mut m = Mem(vec![0; 0x4000]);
        for i in 0..6 {
            m.write32(DATA + data::IMPORTS + 4 * i, ROUTINES + 16 * i);
        }
        (card(), m)
    }

    /// Enter a routine: the frame, and the registers at the first call.
    fn enter(m: &mut Mem, which: u32, args: [u32; 5]) -> [u32; 32] {
        let mut r = [0u32; 32];
        r[1] = SP;
        r[2] = DATA;
        for (i, a) in args.iter().enumerate() {
            m.write32(SP + frame::ARGS + 4 * i as u32, *a);
            r[3 + i] = *a;
        }
        m.write32(SP + frame::STEP, 0);
        m.write32(SP + frame::ROUTINE, which);
        r
    }

    /// Run a routine to its return: each routine it has the loop call
    /// (with its first four arguments), answered by `answer`, then the
    /// result.
    fn run(
        c: &mut AnubusGfx,
        m: &mut Mem,
        which: u32,
        args: [u32; 5],
        mut answer: impl FnMut(&mut Mem, u32, &[u32]) -> u32,
    ) -> (Vec<(u32, [u32; 4])>, u32) {
        let mut r = enter(m, which, args);
        let mut called = Vec::new();
        loop {
            c.guest_call(m, &mut r);
            if r[12] == 0 {
                return (called, r[3]);
            }
            assert!(called.len() < 10, "the loop ends");
            called.push((r[12], [r[3], r[4], r[5], r[6]]));
            r[3] = answer(m, r[12], &r[3..9]);
        }
    }

    #[test]
    fn an_immediate_command_returns_and_another_is_completed() {
        let (mut c, mut m) = loaded();
        // kOpenCommand, immediate: the result comes back, nothing called.
        let (called, result) = run(
            &mut c,
            &mut m,
            0,
            [0, 77, PB, command::OPEN, 4],
            |_, _, _| 0,
        );
        assert_eq!((called.len(), result), (0, 0));
        assert!(c.driver.open);
        // A synchronous status call that fails: IOCommandIsComplete gets
        // the command's identifier and the error, which is also returned.
        m.write16(PB + 26, 99);
        m.write32(PB + 28, REC);
        let (called, result) = run(
            &mut c,
            &mut m,
            0,
            [0, 77, PB, command::STATUS, 1],
            |_, _, _| 0,
        );
        let err = STATUS_ERR as i32 as u32;
        assert_eq!(called.len(), 1);
        assert_eq!(called[0].0, routine("IOCommandIsComplete"));
        assert_eq!(called[0].1[..2], [77, err]);
        assert_eq!(result, err);
        assert_eq!(c.driver.calls, 2, "each command runs once");
    }

    #[test]
    fn initialize_makes_the_blanking_service_and_installs_the_handler() {
        let (mut c, mut m) = loaded();
        // A DriverInitInfo: the reference number, then the device's entry.
        m.write16(PB, 0xFFC9);
        for i in 0..16 {
            m.write8(PB + 2 + i, 0xA0 + i as u8);
        }
        let d = |o: u32| DATA + o;
        let (called, result) = run(
            &mut c,
            &mut m,
            0,
            [0, 5, PB, command::INITIALIZE, 4],
            |m, routine_at, args| {
                if routine_at == routine("VSLNewInterruptService") {
                    m.write32(args[2], 0x5E41_1CE5);
                } else if routine_at == routine("RegistryPropertyGet") {
                    // The first member of driver-ist: set, member.
                    assert_eq!(m.read32(args[3]), 24, "the buffer's size");
                    m.write32(args[2], 0x1111);
                    m.write32(args[2] + 4, 3);
                } else if routine_at == routine("GetInterruptFunctions") {
                    m.write32(args[2], 0xCAFE);
                    m.write32(args[4], 0xE4AB_1E00);
                }
                0
            },
        );
        assert_eq!(result, 0);
        let names: Vec<u32> = called.iter().map(|c| c.0).collect();
        assert_eq!(
            names,
            [
                routine("VSLNewInterruptService"),
                routine("RegistryPropertyGet"),
                routine("GetInterruptFunctions"),
                routine("InstallInterruptFunctions"),
                0xE4AB_1E00,
            ],
            "the enabler last; no completion for an immediate command"
        );
        assert_eq!(
            called[0].1[..3],
            [d(data::ENTRY), VBL_SERVICE, d(data::SERVICE)]
        );
        assert_eq!(
            (0..16)
                .map(|i| m.read8(d(data::ENTRY) + i))
                .collect::<Vec<_>>(),
            (0..16).map(|i| 0xA0 + i as u8).collect::<Vec<_>>(),
            "the entry copied for the routines"
        );
        assert_eq!(
            called[1].1,
            [
                d(data::ENTRY),
                d(data::IST_NAME),
                d(data::IST),
                d(data::IST_SIZE)
            ]
        );
        let name: Vec<u8> = (0..11).map(|i| m.read8(d(data::IST_NAME) + i)).collect();
        assert_eq!(name, b"driver-ist\0");
        assert_eq!(
            called[2].1,
            [0x1111, 3, d(data::REF_CON), d(data::OLD_HANDLER)]
        );
        assert_eq!(called[3].1, [0x1111, 3, 0xCAFE, d(data::TVECTOR_ISR)]);
        assert_eq!(called[4].1[..3], [0x1111, 3, 0xCAFE]);
        assert!(c.driver.handler);
        assert_eq!(c.driver.setup, (step::HANDLER_INSTALLED, 0));

        // The card interrupts once the driver is open, and not while the
        // Mac OS has the interrupt turned off.
        assert!(!c.vbl_enabled());
        run(&mut c, &mut m, 0, [0, 6, PB, command::OPEN, 4], |_, _, _| 0);
        assert!(c.vbl_enabled());
        m.write8(REC, 1);
        m.write16(PB + 26, csc::SET_INTERRUPT);
        m.write32(PB + 28, REC);
        run(
            &mut c,
            &mut m,
            0,
            [0, 7, PB, command::CONTROL, 4],
            |_, _, _| 0,
        );
        assert!(!c.vbl_enabled());
        m.write8(REC, 0);
        run(
            &mut c,
            &mut m,
            0,
            [0, 8, PB, command::CONTROL, 4],
            |_, _, _| 0,
        );
        assert!(c.vbl_enabled());

        // The handler: a pending blank is acknowledged and the Mac OS's
        // service run with the identifier it gave; with none pending it
        // only returns.
        c.vblank();
        assert!(c.irq());
        let (called, result) = run(&mut c, &mut m, 1, [0x1111, 3, 0xCAFE, 1, 0], |_, _, _| 0);
        assert_eq!(called.len(), 1);
        assert_eq!(called[0].0, routine("VSLDoInterruptService"));
        assert_eq!(called[0].1[0], 0x5E41_1CE5);
        assert_eq!(result, 0, "kIsrIsComplete");
        assert!(!c.irq());
        assert_eq!(c.driver.blanks, 1);
        let (called, result) = run(&mut c, &mut m, 1, [0x1111, 3, 0xCAFE, 1, 0], |_, _, _| 0);
        assert_eq!((called.len(), result), (0, 0));

        // Closed, the card is quiet.
        run(
            &mut c,
            &mut m,
            0,
            [0, 9, PB, command::CLOSE, 4],
            |_, _, _| 0,
        );
        assert!(!c.vbl_enabled());
    }

    #[test]
    fn a_set_up_the_mac_os_refuses_leaves_a_driver_without_blanking() {
        let (mut c, mut m) = loaded();
        // The property is not there: nothing more is tried, and
        // kInitializeCommand still succeeds.
        let (called, result) = run(
            &mut c,
            &mut m,
            0,
            [0, 5, PB, command::INITIALIZE, 4],
            |_, at, _| {
                if at == routine("RegistryPropertyGet") {
                    0xFFFF_F5F7
                } else {
                    0
                }
            },
        );
        assert_eq!((called.len(), result), (2, 0));
        assert!(!c.driver.handler);
        assert_eq!(c.driver.setup, (step::IST_READ, 0xFFFF_F5F7));
        run(&mut c, &mut m, 0, [0, 6, PB, command::OPEN, 4], |_, _, _| 0);
        assert!(c.driver.open && !c.vbl_enabled());
        // A system without the video services library's routine (its
        // pointer null): the set-up is not started.
        let (mut c, mut m) = loaded();
        m.write32(DATA + import("VSLNewInterruptService"), 0);
        let (called, result) = run(
            &mut c,
            &mut m,
            0,
            [0, 5, PB, command::INITIALIZE, 4],
            |_, _, _| 0,
        );
        assert_eq!((called.len(), result), (0, 0));
    }

    #[test]
    fn a_start_up_size_is_the_default_mode() {
        let (mut c, mut m) = opened();
        assert!(c.start_at(1920, 1080));
        assert_eq!(c.driver.preferred, Some((7, 130)));
        // A size of one's own joins the list; a wide one stops at 16 bits.
        assert!(c.start_at(2560, 1080));
        assert_eq!(c.modes().len(), 11);
        assert_eq!(c.driver.preferred, Some((11, 130)));
        assert!(c.start_at(5120, 1440));
        assert_eq!(c.driver.preferred, Some((10, 129)));
        assert!(!c.start_at(641, 480) && !c.start_at(6000, 1000));
        assert_eq!(c.driver.preferred, Some((10, 129)), "kept");
        // The default mode's flag follows it; the driver opens there, and
        // a reset keeps it.
        let flags = |c: &mut AnubusGfx, m: &mut Mem, id: u32| {
            m.write32(REC, id);
            assert_eq!(status(c, m, csc::GET_MODE_TIMING), NO_ERR);
            m.read32(REC + 16)
        };
        assert_eq!(flags(&mut c, &mut m, 10), 7, "valid, safe, default");
        assert_eq!(flags(&mut c, &mut m, 1), 3);
        c.reset();
        assert_eq!(c.driver.preferred, Some((10, 129)));
        c.config_mut().write(0x10, BASE);
        assert_eq!(c.driver_io(&mut m, PB, command::OPEN, TOC), NO_ERR);
        assert_eq!(
            (c.mode().width, c.mode().format),
            (5120, PixelFormat::Rgb555)
        );
    }

    #[test]
    fn gray_page_fills_the_frame_in_each_format() {
        let (mut c, mut m) = opened();
        let mut out = Vec::new();
        m.write16(REC + 6, 0);
        assert_eq!(control(&mut c, &mut m, csc::GRAY_PAGE), NO_ERR);
        assert_eq!(&c.vram[..4], &[0, 0xFF, 0, 0xFF]);
        assert_eq!(&c.vram[640..644], &[0xFF, 0, 0xFF, 0], "a checkerboard");
        assert_eq!(c.vram[640 * 480], 0, "nothing past the frame");
        for (depth, grey) in [(129u16, 0x84_8484u32), (130, 0x80_8080)] {
            m.write16(REC, depth);
            m.write32(REC + 2, 2);
            m.write16(REC + 6, 0);
            assert_eq!(control(&mut c, &mut m, csc::SWITCH_MODE), NO_ERR);
            assert_eq!(control(&mut c, &mut m, csc::GRAY_PAGE), NO_ERR);
            assert_eq!(c.frame(&mut out), Some((800, 600)));
            assert!(out.iter().all(|&p| p == grey), "{depth}");
        }
        m.write16(REC + 6, 2);
        assert_eq!(control(&mut c, &mut m, csc::GRAY_PAGE), PARAM_ERR);
    }
}
