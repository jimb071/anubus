//! NuBus slots: address decoding, Declaration ROMs (the sResource trees
//! cards use to identify themselves to the Slot Manager) and a virtual
//! colour video card.
//!
//! Address map (32-bit Macs): slot `s` (9 to E) owns the 16 MB *standard*
//! space `$Fs00_0000-$FsFF_FFFF` and the 256 MB *super-slot* space
//! `$s000_0000-$sFFF_FFFF`. A card's Declaration ROM sits at the top of the
//! standard space.
//!
//! Byte lanes: lane n is the byte at long-word address + n (read off the IIci
//! ROM's own Slot Manager code), so a ROM on lane 0 only has its bytes at
//! addresses that are multiples of 4, ending at `$FsFFFFFC`.
//!
//! Declaration ROM layout (Designing Cards and Drivers for the Macintosh
//! Family, as remembered; not checked against a real Slot Manager): the last
//! 20 bytes are the *format block*: directory offset (4, signed, relative to
//! its own address), length (4), CRC (4), revision (1), format (1, `$01`),
//! test pattern `$5A932BC7` (4), flags (1), byte lanes (1). The CRC rotates a
//! 32-bit accumulator left by one and adds each byte, with the CRC field
//! taken as zero. Lists are 32-bit entries `id << 24 | signed 24-bit offset`
//! (relative to the entry) ending with `$FF000000`; immediates keep the value
//! in the 24 offset bits.

use mac_core::colorfb::{default_clut, max_depth, row_bytes, Clut, ColorFrame, Depth};

/// Byte-lane field of a ROM that sits on lane 0 only ($0F would be all four lanes).
pub const BYTE_LANES_0: u8 = 0xE1;
pub const FIRST_SLOT: u8 = 0x9;
pub const LAST_SLOT: u8 = 0xE;
const TEST_PATTERN: u32 = 0x5A93_2BC7;

/// Which part of a slot an address falls in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// `$Fs00_0000`, 16 MB.
    Standard,
    /// `$s000_0000`, 256 MB.
    Super,
}

/// Split a 32-bit address into (slot, space, offset within the space).
pub fn decode(addr: u32) -> Option<(u8, Space, u32)> {
    let top = (addr >> 24) as u8;
    if (0xF9..=0xFE).contains(&top) {
        return Some((top & 0xF, Space::Standard, addr & 0x00FF_FFFF));
    }
    let nib = (addr >> 28) as u8;
    if (FIRST_SLOT..=LAST_SLOT).contains(&nib) {
        return Some((nib, Space::Super, addr & 0x0FFF_FFFF));
    }
    None
}

/// The base address of a slot's standard space.
pub const fn standard_base(slot: u8) -> u32 {
    0xF000_0000 | ((slot as u32) << 24)
}

/// What a video mode's `vpBaseOffset` must be for a card in `slot` so that
/// the frame buffer is at the start of the super slot space: the distance
/// from the device base (`$Fs00_0000`) to `$s000_0000`, modulo 2^32. Zero for
/// a card that is in no slot yet.
pub const fn frame_offset(slot: u8) -> u32 {
    if slot == 0 {
        return 0;
    }
    super_base(slot).wrapping_sub(standard_base(slot))
}

/// The base address of a slot's super-slot space.
pub const fn super_base(slot: u8) -> u32 {
    (slot as u32) << 28
}

// ---- Declaration ROMs -------------------------------------------------------

/// The rotate-and-add CRC of a Declaration ROM.
pub fn rom_crc(rom: &[u8]) -> u32 {
    rom.iter()
        .fold(0u32, |c, &b| c.rotate_left(1).wrapping_add(u32::from(b)))
}

/// Builds a Declaration ROM image.
#[derive(Default)]
pub struct RomBuilder {
    buf: Vec<u8>,
}

/// One entry of a list: a reference to data placed earlier, or an immediate.
#[derive(Clone, Copy)]
pub enum Entry {
    /// `id`, data at this byte position of the ROM under construction.
    At(u8, usize),
    /// `id`, a 24-bit immediate value.
    Imm(u8, u32),
}

impl RomBuilder {
    pub fn new() -> RomBuilder {
        RomBuilder::default()
    }

    fn pad4(&mut self) {
        while !self.buf.len().is_multiple_of(4) {
            self.buf.push(0);
        }
    }

    /// Raw bytes (padded to a multiple of 4); returns the position.
    pub fn bytes(&mut self, b: &[u8]) -> usize {
        self.pad4();
        let at = self.buf.len();
        self.buf.extend_from_slice(b);
        self.pad4();
        at
    }

    /// A NUL-terminated string; returns its position.
    pub fn cstring(&mut self, s: &str) -> usize {
        let at = self.buf.len();
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
        self.pad4();
        at
    }

    pub fn long(&mut self, v: u32) -> usize {
        let at = self.buf.len();
        self.buf.extend_from_slice(&v.to_be_bytes());
        at
    }

    /// Four 16-bit words (an sRsrc type record) or any word list.
    pub fn words(&mut self, w: &[u16]) -> usize {
        let at = self.buf.len();
        for x in w {
            self.buf.extend_from_slice(&x.to_be_bytes());
        }
        self.pad4();
        at
    }

    /// A list of entries; returns its position. Offsets are relative to each
    /// entry's own address.
    pub fn list(&mut self, entries: &[Entry]) -> usize {
        self.pad4();
        let at = self.buf.len();
        for (i, e) in entries.iter().enumerate() {
            let here = at + 4 * i;
            let word = match *e {
                Entry::At(id, target) => {
                    let rel = target as i64 - here as i64;
                    u32::from(id) << 24 | (rel as u32 & 0x00FF_FFFF)
                }
                Entry::Imm(id, v) => u32::from(id) << 24 | (v & 0x00FF_FFFF),
            };
            self.buf.extend_from_slice(&word.to_be_bytes());
        }
        self.buf.extend_from_slice(&0xFF00_0000u32.to_be_bytes());
        at
    }

    /// Finish: the sResource directory is the list at `directory`.
    pub fn finish(mut self, directory: usize) -> Vec<u8> {
        self.pad4();
        let len = self.buf.len() + 20;
        let dir_field = self.buf.len();
        let rel = directory as i64 - dir_field as i64;
        self.buf
            .extend_from_slice(&(rel as u32 & 0x00FF_FFFF).to_be_bytes());
        self.buf.extend_from_slice(&(len as u32).to_be_bytes());
        let crc_at = self.buf.len();
        self.buf.extend_from_slice(&[0; 4]);
        self.buf.push(1); // ROM revision
        self.buf.push(1); // format: Apple
        self.buf.extend_from_slice(&TEST_PATTERN.to_be_bytes());
        self.buf.push(0); // flags
        self.buf.push(BYTE_LANES_0); // byte lanes: lane 0 only
        let crc = rom_crc(&self.buf);
        self.buf[crc_at..crc_at + 4].copy_from_slice(&crc.to_be_bytes());
        self.buf
    }
}

/// What the Slot Manager would learn about one sResource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SRsrc {
    pub id: u8,
    /// (category, type, driver software, driver hardware), when present.
    pub kind: Option<(u16, u16, u16, u16)>,
    pub name: Option<String>,
    /// `sRsrc_Flags`, when present (bit 1 `fOpenAtStart`, bit 2
    /// `f32BitMode`).
    pub flags: Option<u32>,
    /// Video modes: (width, height, bits per pixel).
    pub modes: Vec<(u16, u16, u16)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RomError {
    TooShort,
    BadPattern,
    BadLength,
    BadCrc,
    BadOffset,
}

/// Validate a Declaration ROM and read its sResource directory.
pub fn parse_rom(rom: &[u8]) -> Result<Vec<SRsrc>, RomError> {
    if rom.len() < 20 {
        return Err(RomError::TooShort);
    }
    let fb = rom.len() - 20;
    let be32 = |o: usize| -> u32 { u32::from_be_bytes(rom[o..o + 4].try_into().expect("4 bytes")) };
    if be32(fb + 14) != TEST_PATTERN || !matches!(rom[rom.len() - 1], 0x0F | BYTE_LANES_0) {
        return Err(RomError::BadPattern);
    }
    if be32(fb + 4) as usize != rom.len() {
        return Err(RomError::BadLength);
    }
    let mut copy = rom.to_vec();
    copy[fb + 8..fb + 12].fill(0);
    if rom_crc(&copy) != be32(fb + 8) {
        return Err(RomError::BadCrc);
    }
    let rel = |at: usize, word: u32| -> Result<usize, RomError> {
        let off = ((word << 8) as i32 >> 8) as i64;
        let to = at as i64 + off;
        (0..rom.len() as i64)
            .contains(&to)
            .then_some(to as usize)
            .ok_or(RomError::BadOffset)
    };
    // Walk a list into (id, word-at, word) triples.
    let walk = |start: usize| -> Result<Vec<(u8, usize, u32)>, RomError> {
        let mut v = Vec::new();
        let mut at = start;
        loop {
            if at + 4 > rom.len() {
                return Err(RomError::BadOffset);
            }
            let w = be32(at);
            if w >> 24 == 0xFF {
                return Ok(v);
            }
            v.push(((w >> 24) as u8, at, w));
            at += 4;
        }
    };
    let cstr = |at: usize| -> String {
        let end = rom[at..]
            .iter()
            .position(|&b| b == 0)
            .map_or(rom.len(), |p| at + p);
        String::from_utf8_lossy(&rom[at..end]).into_owned()
    };
    let w16 = |at: usize| u16::from_be_bytes([rom[at], rom[at + 1]]);
    let dir = rel(fb, be32(fb))?;
    let mut out = Vec::new();
    for (id, at, word) in walk(dir)? {
        let list = rel(at, word)?;
        let mut r = SRsrc {
            id,
            kind: None,
            name: None,
            flags: None,
            modes: Vec::new(),
        };
        for (eid, eat, eword) in walk(list)? {
            match eid {
                0x01 => {
                    let p = rel(eat, eword)?;
                    r.kind = Some((w16(p), w16(p + 2), w16(p + 4), w16(p + 6)));
                }
                0x02 => r.name = Some(cstr(rel(eat, eword)?)),
                0x07 => r.flags = Some(eword & 0x00FF_FFFF),
                // Video mode sResources: each a list whose first entry is the
                // video parameter block (bounds and pixel size).
                0x80..=0xFE => {
                    let (mut w, mut h, mut bits) = (0, 0, 0);
                    for (mid, mat, mword) in walk(rel(eat, eword)?)? {
                        if mid == 0x01 {
                            let p = rel(mat, mword)?;
                            h = w16(p + 14) - w16(p + 10);
                            w = w16(p + 16) - w16(p + 12);
                            bits = w16(p + 36);
                        }
                    }
                    r.modes.push((w, h, bits));
                }
                _ => {}
            }
        }
        out.push(r);
    }
    Ok(out)
}

// ---- cards and the slot manager ----------------------------------------------

/// A card in a NuBus slot. (`Send`: a machine is built on a worker thread.)
pub trait NubusCard: Send {
    fn name(&self) -> &str;
    /// For tests and tools that need the concrete card.
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    /// The Declaration ROM image (byte lane 0).
    fn rom(&self) -> &[u8];
    /// A byte at an offset of the standard or super-slot space (outside the
    /// ROM window); `None` is a bus error (nothing answers).
    fn read8(&mut self, space: Space, off: u32) -> Option<u8>;
    fn write8(&mut self, space: Space, off: u32, v: u8) -> bool;
    /// What kind of card this is when it is built again from a saved state
    /// (`"color-video"`); empty for a card that cannot be saved.
    fn kind(&self) -> &'static str {
        ""
    }
    /// The card's variable state (CLUT, mode, video RAM) for a save state.
    fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }
    /// The card's screen, if it is a video card.
    fn color_frame(&self) -> Option<ColorFrame<'_>> {
        None
    }
    /// The card was put into `slot` (a Declaration ROM may depend on it).
    fn set_slot(&mut self, _slot: u8) {}
    /// The Slot Manager starts to look at the slot (it tests the last byte of
    /// the slot's space first): the moment a card can present a changed
    /// Declaration ROM.
    fn slot_scan(&mut self) {}
    /// The memory at the start of the card's super slot space, for word and
    /// long accesses without a call per byte (a video card's frame buffer).
    fn super_ram(&mut self) -> Option<&mut [u8]> {
        None
    }
    /// A byte of the card's memory (outside the ROM window) without any of
    /// a read's side effects: `None` for registers and anything that is not
    /// plain memory (a debugger's view; see [`NubusSlots::peek8`]).
    fn peek8(&self, _space: Space, _off: u32) -> Option<u8> {
        None
    }
    /// The bus reset line (power-on, a reset, the processor's RESET
    /// instruction at the start of the ROM): interrupts off.
    fn reset(&mut self) {}
    /// The start of a vertical blanking interval (once a frame).
    fn vblank(&mut self) {}
    /// Whether the card asserts its slot interrupt line.
    fn irq(&self) -> bool {
        false
    }
}

/// The six slots of a NuBus Macintosh.
#[derive(Default)]
pub struct NubusSlots {
    slots: [Option<Box<dyn NubusCard>>; 6],
}

impl NubusSlots {
    pub fn new() -> NubusSlots {
        NubusSlots::default()
    }

    pub fn install(&mut self, slot: u8, card: Box<dyn NubusCard>) -> bool {
        if !(FIRST_SLOT..=LAST_SLOT).contains(&slot) {
            return false;
        }
        let mut card = card;
        card.set_slot(slot);
        self.slots[usize::from(slot - FIRST_SLOT)] = Some(card);
        true
    }

    pub fn remove(&mut self, slot: u8) -> Option<Box<dyn NubusCard>> {
        if !(FIRST_SLOT..=LAST_SLOT).contains(&slot) {
            return None;
        }
        self.slots[usize::from(slot - FIRST_SLOT)].take()
    }

    pub fn card(&self, slot: u8) -> Option<&dyn NubusCard> {
        if !(FIRST_SLOT..=LAST_SLOT).contains(&slot) {
            return None;
        }
        self.slots[usize::from(slot - FIRST_SLOT)].as_deref()
    }

    /// Every installed card with its slot.
    pub fn iter(&self) -> impl Iterator<Item = (u8, &dyn NubusCard)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((FIRST_SLOT + i as u8, c.as_deref()?)))
    }

    /// `n` bytes of card memory at `addr` in a super slot space, when the
    /// card there has plain memory at that offset.
    #[inline]
    pub fn super_slice(&mut self, addr: u32, n: usize) -> Option<&mut [u8]> {
        let slot = (addr >> 28) as u8;
        if !(FIRST_SLOT..=LAST_SLOT).contains(&slot) {
            return None;
        }
        let off = (addr & 0x0FFF_FFFF) as usize;
        self.slots[usize::from(slot - FIRST_SLOT)]
            .as_mut()?
            .super_ram()?
            .get_mut(off..off + n)
    }

    /// The first video card, to draw on.
    pub fn video_card_mut(&mut self) -> Option<&mut VideoCard> {
        self.slots
            .iter_mut()
            .flatten()
            .find_map(|c| c.as_any_mut().downcast_mut::<VideoCard>())
    }

    /// The bus reset line: every card goes back to its power-on state.
    pub fn reset(&mut self) {
        for c in self.slots.iter_mut().flatten() {
            c.reset();
        }
    }

    /// Tell every card that a vertical blanking interval starts.
    pub fn vblank(&mut self) {
        for c in self.slots.iter_mut().flatten() {
            c.vblank();
        }
    }

    /// The slot interrupt lines: bit n is slot `$9 + n`, set while the card
    /// there asserts its interrupt.
    pub fn irq_lines(&self) -> u8 {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, c)| c.as_ref().is_some_and(|c| c.irq()))
            .fold(0, |a, (i, _)| a | 1 << i)
    }

    /// Whether `addr` is in a card's register block (an access there can
    /// change its interrupt line).
    pub fn is_register(addr: u32) -> bool {
        addr >> 28 == 0xF && addr & 0xF_FFFF >= vreg::BASE
    }

    /// The first video card (with its slot).
    pub fn video_card(&self) -> Option<(u8, &VideoCard)> {
        self.iter()
            .find_map(|(slot, c)| Some((slot, c.as_any().downcast_ref::<VideoCard>()?)))
    }

    /// The first video card's screen.
    pub fn color_frame(&self) -> Option<ColorFrame<'_>> {
        self.slots.iter().flatten().find_map(|c| c.color_frame())
    }

    /// What a read of `addr` would return, for the cards' memory and
    /// Declaration ROMs only, and without side effects (no slot scan, no
    /// register read): `None` for registers and empty addresses.
    pub fn peek8(&self, addr: u32) -> Option<u8> {
        let (slot, space, off) = decode(addr)?;
        let card = self.slots[usize::from(slot - FIRST_SLOT)].as_ref()?;
        if space == Space::Standard {
            let rom = card.rom();
            let from_top = 0x00FF_FFFC_u32.wrapping_sub(off & !3);
            if off >= 0x00FF_FFFC - 4 * (rom.len() as u32 - 1) {
                return Some(if off & 3 == 0 {
                    rom[rom.len() - 1 - (from_top / 4) as usize]
                } else {
                    0
                });
            }
        }
        card.peek8(space, off)
    }

    pub fn read8(&mut self, addr: u32) -> Option<u8> {
        let (slot, space, off) = decode(addr)?;
        let card = self.slots[usize::from(slot - FIRST_SLOT)].as_mut()?;
        if space == Space::Standard {
            if off == 0x00FF_FFFF {
                card.slot_scan();
            }
            let rom = card.rom();
            // Byte lane n of a long word is the byte at address + n: a ROM on
            // lane 0 only has its bytes at addresses that are multiples of 4,
            // the last one at $FsFFFFFC (the Slot Manager walks down from
            // $FsFFFFFF testing each byte for the byte-lanes pattern).
            let from_top = 0x00FF_FFFC_u32.wrapping_sub(off & !3);
            if off >= 0x00FF_FFFC - 4 * (rom.len() as u32 - 1) {
                return Some(if off & 3 == 0 {
                    rom[rom.len() - 1 - (from_top / 4) as usize]
                } else {
                    0
                });
            }
        }
        card.read8(space, off)
    }

    pub fn write8(&mut self, addr: u32, v: u8) -> bool {
        let Some((slot, space, off)) = decode(addr) else {
            return false;
        };
        self.slots[usize::from(slot - FIRST_SLOT)]
            .as_mut()
            .is_some_and(|c| c.write8(space, off, v))
    }

    /// Big-endian read of 1, 2 or 4 bytes.
    pub fn read(&mut self, addr: u32, bytes: u32) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..bytes {
            v = (v << 8) | u32::from(self.read8(addr.wrapping_add(i))?);
        }
        Some(v)
    }

    pub fn write(&mut self, addr: u32, bytes: u32, val: u32) -> bool {
        (0..bytes).all(|i| self.write8(addr.wrapping_add(i), (val >> (8 * (bytes - 1 - i))) as u8))
    }
}

// ---- a colour video card ------------------------------------------------------

/// Registers of the virtual card, in the standard space.
pub mod vreg {
    /// First register offset; video RAM is below it.
    pub const BASE: u32 = crate::vcv_driver::REGS;
    /// CLUT write index (byte); writing it restarts the R, G, B sequence.
    pub const CLUT_INDEX: u32 = BASE;
    /// CLUT data (byte): three writes, red, green, blue, then the index
    /// advances.
    pub const CLUT_DATA: u32 = BASE + 4;
    /// Pixel depth in bits (1, 2, 4, 8, 16, 24); writing sets the mode.
    pub const DEPTH: u32 = BASE + 8;
    /// Resolution index (into `colorfb::MODES`).
    pub const RES: u32 = BASE + 0xC;
    /// Vertical-blank flag (read clears it, and with it the interrupt).
    pub const VBL: u32 = BASE + 0x10;
    /// Interrupt enable (bit 0): the card asserts its slot interrupt line
    /// while the vertical-blank flag is set.
    pub const IRQ_ENABLE: u32 = BASE + 0x14;
    /// The spID of the video sResource the driver was opened for (written by
    /// its Open): a card with monitor settings takes that setting's screen
    /// size.
    pub const ACTIVE: u32 = BASE + 0x18;
    /// The spID of the setting the card starts with (the one sResource the
    /// Mac OS opens at start-up); SetDefaultMode writes it.
    pub const DEFAULT: u32 = BASE + 0x1C;
    /// The blitter (big-endian fields): destination x and y (signed words),
    /// width and height (words), source x and y (signed words), a colour
    /// (long: a pixel value of the current depth), an 8x8 one-bit pattern
    /// (8 bytes), a background colour (long), then the command byte, a status
    /// byte and the pattern origin x and y (bytes). Writing the command
    /// runs it on the visible frame, clipped to the screen:
    /// 1 = fill with the colour, 2 = copy from the source (overlap safe),
    /// 3 = pattern fill (colour where a pattern bit is set, background where
    /// it is clear), 4 = invert. The status reads 0 when pixels were drawn,
    /// 1 when nothing was (all clipped away, or an unknown command).
    pub const BLT_DST_X: u32 = BASE + 0x20;
    pub const BLT_DST_Y: u32 = BASE + 0x22;
    pub const BLT_WIDTH: u32 = BASE + 0x24;
    pub const BLT_HEIGHT: u32 = BASE + 0x26;
    pub const BLT_SRC_X: u32 = BASE + 0x28;
    pub const BLT_SRC_Y: u32 = BASE + 0x2A;
    pub const BLT_COLOR: u32 = BASE + 0x2C;
    pub const BLT_PATTERN: u32 = BASE + 0x30;
    pub const BLT_BACKGROUND: u32 = BASE + 0x38;
    pub const BLT_COMMAND: u32 = BASE + 0x3C;
    pub const BLT_STATUS: u32 = BASE + 0x3D;
    pub const BLT_ORIGIN_X: u32 = BASE + 0x3E;
    pub const BLT_ORIGIN_Y: u32 = BASE + 0x3F;
    pub const BLT_FILL: u8 = 1;
    pub const BLT_COPY: u8 = 2;
    pub const BLT_PATTERN_FILL: u8 = 3;
    pub const BLT_INVERT: u8 = 4;
    /// The driver's mailbox: the first 32 bytes of a csParam record, written
    /// by the driver before a call and read back after it.
    pub const MBOX: u32 = BASE + 0x40;
    /// Writing a csCode here (bit 7 set for Status, clear for Control) runs
    /// the call on the record in `MBOX` ([`super::VideoCard::driver_call`]).
    pub const CALL: u32 = BASE + 0x60;
    /// How many bytes of `MBOX` the call changed (the driver copies that
    /// many back to the record).
    pub const OUT_LEN: u32 = BASE + 0x61;
    /// How many bytes of `AUX` go to the address in `AUX_PTR` (a block the
    /// record points at); 0 for none.
    pub const AUX_LEN: u32 = BASE + 0x62;
    /// After a `cscSwitchMode` that worked: the spID of the monitor setting
    /// now shown, which the driver puts in its DCE's `dCtlSlotId`; 0 after
    /// any other call.
    pub const SLOT_ID: u32 = BASE + 0x63;
    /// The call's result code (a word).
    pub const RESULT: u32 = BASE + 0x64;
    pub const AUX_PTR: u32 = BASE + 0x68;
    pub const AUX: u32 = BASE + 0x70;
    /// One past the last mailbox register.
    pub const MBOX_END: u32 = BASE + 0xA0;
    /// The frame buffer's address for a caller in 32-bit mode (a long,
    /// read only): what the driver returns as csBaseAddr.
    pub const FRAME_BASE: u32 = BASE + 0xA0;
    /// The same for a caller in 24-bit mode.
    pub const FRAME_BASE_24: u32 = BASE + 0xA4;
}

/// The names a profile or a caller gives this card: `anubus-gfx`, as the
/// PCI card of the Power Macs is called (the two are one design: a frame
/// buffer of the emulator's own with its driver in its ROM), and
/// `color-video`, what it was called first.
pub const VIDEO_CARD_NAMES: [&str; 2] = ["anubus-gfx", "color-video"];

/// Whether `name` is this card ([`VIDEO_CARD_NAMES`]).
pub fn is_video_card(name: &str) -> bool {
    VIDEO_CARD_NAMES.contains(&name)
}

/// The kind a saved SE/30 built-in video has ([`VideoCard::se30`]): a
/// state's cards of this kind or of [`VIDEO_CARD_NAMES`] are rebuilt by
/// [`VideoCard::from_state`].
pub const SE30_VIDEO_KIND: &str = "se30-video";

/// The Anubus Virtual Display for NuBus: a card with video RAM and a
/// 256-entry CLUT, showing 512x384 to 5120x1440 at 1 to 24 bits per pixel
/// as far as its VRAM and QuickDraw's row length allow.
///
/// A card of the emulator's own design: its Declaration ROM (made here, no
/// file) holds the board sResource, a video sResource per monitor setting
/// with a mode per depth, and the 68k driver of `vcv_driver`.
pub struct VideoCard {
    rom: Vec<u8>,
    vram: Vec<u8>,
    width: u32,
    height: u32,
    depth: Depth,
    clut: Clut,
    clut_index: u8,
    clut_phase: u8,
    vbl: bool,
    irq_enable: bool,
    /// The slot the card is in (0 = not installed yet).
    slot: u8,
    /// A card with one fixed screen size (its monitor): the only resolution
    /// its Declaration ROM lists, whatever the driver writes to `RES`.
    native: Option<(u32, u32)>,
    /// The monitor settings of such a card: screen sizes, one video
    /// sResource each (spID `$80` + index).
    sizes: Vec<(u32, u32)>,
    /// Index of the setting the Mac OS opens at the next start.
    selected: usize,
    /// The blitter registers (`vreg::BLT_DST_X` onwards).
    blt: [u8; 0x20],
    /// Blitter commands run through the registers (diagnostics).
    pub blits: u64,
    /// The setting (index into `sizes`) whose video sResource has
    /// `fOpenAtStart` in the Declaration ROM the running system read: the
    /// selected one each time the slot is scanned.
    opened: usize,
    /// Register and video RAM writes so far (diagnostics).
    pub reg_writes: u32,
    pub vram_writes: u32,
    /// The first register writes (offset, value), diagnostics.
    pub reg_log: Vec<(u32, u8)>,
    /// The driver's mailbox and what a call left in it (`vreg::MBOX` to
    /// `vreg::MBOX_END`). Used within one driver call: not part of a state.
    mbox: [u8; 0x60],
    /// The calls the model answered: (Status, csCode, result), the first
    /// 4,096 (diagnostics).
    pub calls: Vec<(bool, u8, i16)>,
    /// Modes taken by `cscSwitchMode` (diagnostics).
    pub switches: u32,
    /// Times the driver was opened since the bus was reset: one for each
    /// screen the Mac made of this card (diagnostics).
    pub opens: u32,
    /// The SE/30's built-in video ([`VideoCard::se30`]).
    se30: bool,
    /// The frame is in the standard space, as the IIx-family ROM's Slot
    /// Manager needs ([`VideoCard::in_standard_space`]).
    std_frame: bool,
    /// The SE/30 shows its alternate screen buffer (VIA1 PA6 driven low).
    alt_page: bool,
}

/// The SE/30's video RAM: 64 KB at the start of slot `$E`'s standard space.
pub const SE30_VRAM: usize = 0x1_0000;
/// Where the SE/30's main screen buffer starts in its video RAM
/// (`$FE00_8040`); the alternate buffer is `$8000` below it.
pub const SE30_MAIN: u32 = 0x8040;
pub const SE30_ALT: u32 = 0x0040;
/// The SE/30's screen.
pub const SE30_SIZE: (u32, u32) = (512, 342);
/// The board name of the SE/30's built-in video.
pub const SE30_BOARD_NAME: &str = "Macintosh SE/30 Video";

impl VideoCard {
    /// `vram_kb` of video RAM (at least 256).
    pub fn new(vram_kb: usize) -> VideoCard {
        let vram_kb = vram_kb.max(256);
        let (w, h) = (640u32, 480u32);
        let mut c = VideoCard {
            rom: Vec::new(),
            vram: vec![0; vram_kb * 1024],
            width: w,
            height: h,
            depth: Depth::Bpp1,
            clut: default_clut(Depth::Bpp1),
            clut_index: 0,
            clut_phase: 0,
            vbl: false,
            irq_enable: false,
            slot: 0,
            native: None,
            sizes: Vec::new(),
            selected: 0,
            opened: 0,
            blt: [0; 0x20],
            blits: 0,
            reg_writes: 0,
            vram_writes: 0,
            reg_log: Vec::new(),
            mbox: [0; 0x60],
            calls: Vec::new(),
            switches: 0,
            opens: 0,
            se30: false,
            std_frame: false,
            alt_page: false,
        };
        c.rom = c.declaration_rom();
        c
    }

    /// The SE/30's built-in video, as its slot `$E` pseudo-card: 64 KB of
    /// video RAM in the standard space (`$FE00_0000`), one 512x342 1-bit
    /// screen with its main buffer at `$FE00_8040` and an alternate one at
    /// `$FE00_0040` ([`VideoCard::set_alt_page`]). Apple's Declaration ROM
    /// for it is not available here: this one is built like the Anubus
    /// card's, with the same driver, limited to that screen. The frame is
    /// in the standard space so that a 24-bit system reaches it
    /// (`$E0_8040`).
    pub fn se30() -> VideoCard {
        let mut c = VideoCard::new(256);
        c.vram = vec![0; SE30_VRAM];
        c.se30 = true;
        c.std_frame = true;
        (c.width, c.height) = SE30_SIZE;
        c.native = Some(SE30_SIZE);
        c.sizes = vec![SE30_SIZE];
        c.selected = 0;
        c.open_at_start(0);
        c
    }

    /// Whether this is the SE/30's built-in video.
    pub fn is_se30(&self) -> bool {
        self.se30
    }

    /// The card laid out for the Slot Manager of the IIx-family ROM
    /// (`97221136`: the SE/30, IIx and IIcx), which starts the Mac in
    /// 24-bit mode and reaches a card only through its standard space: the
    /// frame is at the start of the standard space (`$Fs00_0000`, `$s0_0000`
    /// in 24-bit mode) instead of the super slot space, the video
    /// sResources do not claim `f32BitMode` (with it that Slot Manager
    /// left the system corrupted), and only the modes whose frame fits
    /// below the registers (960 KB) are offered.
    pub fn in_standard_space(mut self) -> VideoCard {
        self.std_frame = true;
        self.rom = self.declaration_rom();
        self
    }

    /// Whether the card is laid out by [`VideoCard::in_standard_space`].
    pub fn is_in_standard_space(&self) -> bool {
        self.std_frame
    }

    /// Video RAM a mode's frame may use: below the registers when the
    /// frame is in the standard space.
    fn frame_room(&self) -> usize {
        if self.std_frame {
            self.vram.len().min(vreg::BASE as usize)
        } else {
            self.vram.len()
        }
    }

    /// Show the alternate screen buffer (the SE/30's VIA1 PA6 low).
    pub fn set_alt_page(&mut self, alt: bool) {
        self.alt_page = alt;
    }

    /// The offset in video RAM of the shown frame.
    fn frame_start(&self) -> usize {
        match (self.se30, self.alt_page) {
            (false, _) => 0,
            (true, false) => SE30_MAIN as usize,
            (true, true) => SE30_ALT as usize,
        }
    }

    /// `vpBaseOffset`: from the device base to the frame.
    fn base_offset(&self) -> u32 {
        match (self.se30, self.std_frame) {
            (true, _) => SE30_MAIN,
            (false, true) => 0,
            (false, false) => frame_offset(self.slot),
        }
    }

    /// The frame's address for a 32-bit caller (the driver's csBaseAddr).
    fn frame_base(&self) -> u32 {
        if self.std_frame {
            standard_base(self.slot) + self.base_offset()
        } else {
            super_base(self.slot)
        }
    }

    /// The frame's address for a 24-bit caller: the slot's 1 MB at `$s0_0000`.
    fn frame_base_24(&self) -> u32 {
        if self.std_frame {
            (u32::from(self.slot) << 20) + self.base_offset()
        } else {
            super_base(self.slot)
        }
    }

    /// A card whose screen is always `width`x`height` (a monitor of that
    /// size): it starts there in 1 bit and its Declaration ROM lists the
    /// depths the video RAM and QuickDraw's row length allow, as mode IDs
    /// `$80` (1 bit) to `$85`. `None` for a size no card can show.
    pub fn with_resolution(vram_kb: usize, width: u32, height: u32) -> Option<VideoCard> {
        if !mac_core::colorfb::screen_size_ok(width, height) {
            return None;
        }
        let mut c = VideoCard::new(vram_kb);
        if mac_core::colorfb::vram_required(width, height, Depth::Bpp1) > c.vram.len() {
            return None;
        }
        // The settings offered: the usual sizes whose 1-bit frame the video
        // RAM holds, and this one.
        c.sizes = mac_core::colorfb::SCREEN_SIZES
            .iter()
            .copied()
            .filter(|&(w, h)| mac_core::colorfb::vram_required(w, h, Depth::Bpp1) <= c.vram.len())
            .collect();
        if !c.sizes.contains(&(width, height)) {
            c.sizes.push((width, height));
        }
        c.selected = c
            .sizes
            .iter()
            .position(|&s| s == (width, height))
            .unwrap_or(0);
        c.native = Some((width, height));
        c.width = width;
        c.height = height;
        c.open_at_start(c.selected);
        Some(c)
    }

    /// Rebuild the Declaration ROM with `fOpenAtStart` on the setting
    /// `first`: the one the Mac opens as this card's screen.
    fn open_at_start(&mut self, first: usize) {
        self.opened = first;
        self.rom = self.declaration_rom();
    }

    /// The setting (index into `sizes`) behind an spID: setting `i` is
    /// always spID `$80 + i`, because the Mac OS remembers a screen by its
    /// slot and spID (parameter RAM `$80`/`$81`).
    fn setting_of(&self, sp_id: u8) -> Option<usize> {
        let i = usize::from(sp_id.checked_sub(0x80)?);
        (i < self.sizes.len()).then_some(i)
    }

    /// The spID of the setting the card starts with: what the machine puts
    /// in parameter RAM `$81` when this card is the start-up screen. `None`
    /// for a card without settings.
    pub fn start_id(&self) -> Option<u8> {
        (!self.sizes.is_empty()).then(|| 0x80 + self.selected as u8)
    }

    /// The visible frame as a blitter surface over the video RAM itself.
    pub fn surface(&mut self) -> crate::blit::Surface<'_> {
        let start = self.frame_start();
        crate::blit::Surface {
            width: self.width,
            height: self.height,
            stride: row_bytes(self.width, self.depth),
            bits: self.depth.storage_bits(),
            vram: &mut self.vram[start..],
        }
    }

    /// Bytes per row of the visible frame.
    pub fn stride(&self) -> usize {
        row_bytes(self.width, self.depth)
    }

    /// Run the blitter command `cmd` with the register contents.
    fn run_blit(&mut self, cmd: u8) {
        use crate::blit::Rect;
        let b = self.blt;
        let word = |i: usize| i32::from(i16::from_be_bytes([b[i], b[i + 1]]));
        let size = |i: usize| i32::from(u16::from_be_bytes([b[i], b[i + 1]]));
        let long = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let dst = Rect::new(word(0), word(2), size(4), size(6));
        let (colour, background) = (long(0xC), long(0x18));
        let mut pat = [0u8; 8];
        pat.copy_from_slice(&b[0x10..0x18]);
        let origin = (i32::from(b[0x1E]), i32::from(b[0x1F]));
        let src = (word(8), word(0xA));
        let mut s = self.surface();
        let drew = match cmd {
            vreg::BLT_FILL => s.fill(dst, colour),
            vreg::BLT_COPY => s.copy(src, dst),
            vreg::BLT_PATTERN_FILL => s.pattern(dst, pat, colour, background, origin),
            vreg::BLT_INVERT => s.invert(dst),
            _ => false,
        };
        self.blits += 1;
        self.blt[0x1D] = u8::from(!drew);
    }

    /// The monitor settings of a card made by [`VideoCard::with_resolution`]
    /// (the video sResource of setting i has spID `$80 + i`).
    pub fn settings(&self) -> &[(u32, u32)] {
        &self.sizes
    }

    /// The screen size the card starts with at the next start-up: the
    /// setting the guest chose last (Monitors > Options, through the driver's
    /// SetDefaultMode), or the one it was built with.
    pub fn selected_size(&self) -> Option<(u32, u32)> {
        self.sizes.get(self.selected).copied()
    }

    /// The spID of the video sResource for `size`.
    pub fn sp_id_of(&self, size: (u32, u32)) -> Option<u8> {
        let i = self.sizes.iter().position(|&s| s == size)?;
        Some(0x80 + i as u8)
    }

    /// The driver was opened for the sResource `sp_id`: its screen, 1 bit.
    fn activate(&mut self, sp_id: u8) {
        if let Some((w, h)) = self.setting_of(sp_id).map(|i| self.sizes[i]) {
            self.native = Some((w, h));
            self.width = w;
            self.height = h;
            self.depth = Depth::Bpp1;
            self.clut = default_clut(Depth::Bpp1);
        }
    }

    /// Make the sResource `sp_id` the one that is opened at start-up.
    fn set_default(&mut self, sp_id: u8) -> bool {
        // The ROM is the same until the slot is scanned again.
        match self.setting_of(sp_id) {
            Some(i) => {
                self.selected = i;
                true
            }
            None => self.sizes.is_empty(),
        }
    }

    /// The fixed screen size, if the card has one.
    pub fn native(&self) -> Option<(u32, u32)> {
        self.native
    }

    /// The Declaration ROM, laid out like the IIci's own built-in video
    /// sResource (read from its ROM): board sResource, then a video sResource
    /// with its type, name, driver directory (`sRsrc_DrvrDir`: the 68k driver
    /// in `vcv_driver`), hardware ID, the VRAM window (`minorBaseOS` and
    /// `minorLength`) and one mode sResource per resolution and depth the
    /// VRAM can hold, ID from `colorfb::mode_id` (`$80` is 640x480 at 1 bit, the
    /// start-up mode; the large resolutions have IDs `$98`-`$B5`).
    fn declaration_rom(&self) -> Vec<u8> {
        let mut b = RomBuilder::new();
        // Board sResource.
        let board_type = b.words(&[1, 0, 0, 0]);
        let board_name = b.cstring(self.name());
        let vendor = b.cstring("Anubus");
        let part = b.cstring("anubus-gfx");
        let vendor_list = b.list(&[Entry::At(0x01, vendor), Entry::At(0x04, part)]);
        let board = b.list(&[
            Entry::At(0x01, board_type),
            Entry::At(0x02, board_name),
            Entry::Imm(0x20, 0x0001),
            // sRsrc_VendorInfo is $24: $22 is PrimaryInit, which the
            // Slot Manager of the `97221136` ROM runs (and on failing
            // disables the slot); the later ROMs and System 7 did not.
            Entry::At(0x24, vendor_list),
        ]);
        // The driver sBlock: its length (including the length long), then the code.
        let mut block = ((crate::vcv_driver::DRIVER.len() + 4) as u32)
            .to_be_bytes()
            .to_vec();
        block.extend_from_slice(crate::vcv_driver::DRIVER);
        let driver = b.bytes(&block);
        let drvr_dir = b.list(&[Entry::At(0x02, driver)]); // sMacOS68020
        let vtype = b.words(&[3, 1, 1, 0x0200]);
        let vname = b.cstring("Display_Video_Anubus_GFX");
        // The device base the Slot Manager computes is the slot's 1 MB window
        // in the standard space ($FsS0_0000: the ROM's start-up video code
        // does not take a video sResource without `MinorBaseOS`). That window
        // cannot hold a frame of more than 960 KB, so each mode's
        // `vpBaseOffset` leads from there to the super slot space
        // ($s000_0000), where the whole video RAM is.
        let minor_base = b.long(0);
        let minor_len = b.long(self.vram.len().min(crate::vcv_driver::REGS as usize) as u32);
        let frame_offset = self.base_offset();
        // A card with monitor settings has one video sResource per screen
        // size (spID $80 + index), each listing that size alone under the IDs
        // of resolution 1 ($80-$85); the other kind has one sResource with
        // every size of `MODES`.
        let families: Vec<Vec<(usize, (u32, u32))>> = if self.sizes.is_empty() {
            vec![mac_core::colorfb::MODES
                .iter()
                .copied()
                .enumerate()
                .collect()]
        } else {
            self.sizes.iter().map(|&size| vec![(1, size)]).collect()
        };
        let mut directory = vec![Entry::At(0x01, board)];
        for (family, sizes) in families.into_iter().enumerate() {
            let mut mode_entries = Vec::new();
            for (ri, (w, h)) in sizes {
                for (di, depth) in Depth::ALL.iter().enumerate() {
                    if mac_core::colorfb::vram_required(w, h, *depth) > self.frame_room()
                        || !mac_core::colorfb::row_fits(w, *depth)
                        || (self.se30 && di > 0)
                    {
                        continue;
                    }
                    let direct = !depth.indexed();
                    let vp = vp_block(frame_offset, w, h, *depth);
                    let params = b.bytes(&vp);
                    let list = b.list(&[
                        Entry::At(0x01, params),
                        Entry::Imm(0x03, 1),
                        Entry::Imm(0x04, if direct { 2 } else { 0 }),
                    ]);
                    // ID 0 (the 1-bit start-up mode every video sResource must have) is 640x480.
                    mode_entries.push(Entry::At(mac_core::colorfb::mode_id(ri, di), list));
                }
            }
            let mut video_list = vec![
                Entry::At(0x01, vtype),
                Entry::At(0x02, vname),
                Entry::At(0x04, drvr_dir),
                // sRsrc_Flags: f32BitMode (the device base is a 32-bit address)
                // and, for the setting the card starts with, fOpenAtStart. The
                // ROM's start-up code opens the screen parameter RAM names
                // ($80 slot, $81 spID; the slot's first video sResource when
                // that names none) and every sResource that has fOpenAtStart,
                // so one setting has the flag and the machine keeps parameter
                // RAM pointing at the same one; the others stay in the slot
                // resource table for Monitors to list.
                Entry::Imm(
                    0x07,
                    match (family == self.opened, self.std_frame) {
                        (true, false) => 0x0006,
                        (false, false) => 0x0004,
                        (true, true) => 0x0002,
                        (false, true) => 0x0000,
                    },
                ),
                Entry::Imm(0x08, 1),
                Entry::At(0x0A, minor_base),
                Entry::At(0x0B, minor_len),
            ];
            // The Slot Manager walks sResource lists in ascending ID order.
            mode_entries.sort_by_key(|e| match e {
                Entry::At(id, _) | Entry::Imm(id, _) => *id,
            });
            video_list.extend(mode_entries);
            let video = b.list(&video_list);
            directory.push(Entry::At(0x80 + family as u8, video));
        }
        let dir = b.list(&directory);
        b.finish(dir)
    }

    // ---- the driver's calls the model answers -----------------------------

    /// The display mode IDs the Display Manager's calls use: the spID of
    /// each monitor setting's video sResource, or `$80` alone for a card
    /// without settings.
    fn display_ids(&self) -> std::ops::Range<u32> {
        0x80..0x80 + self.sizes.len().max(1) as u32
    }

    /// The screen size of display mode `id`.
    fn display_size(&self, id: u32) -> Option<(u32, u32)> {
        if self.sizes.is_empty() {
            return (id == 0x80).then_some((self.width, self.height));
        }
        let sp_id = u8::try_from(id).ok()?;
        self.setting_of(sp_id).map(|i| self.sizes[i])
    }

    /// The display mode shown now.
    fn display_id(&self) -> u32 {
        self.sp_id_of((self.width, self.height))
            .map_or(0x80, u32::from)
    }

    /// The display mode the card starts with next time.
    fn default_id(&self) -> u32 {
        u32::from(self.start_id().unwrap_or(0x80))
    }

    /// How many depths (from 1 bit up, `Depth::ALL` order) a screen of this
    /// size is offered at: the frame fits the video RAM and a row is short
    /// enough for QuickDraw. Depth mode `$80 + n` is depth `n`.
    fn depths_for(&self, w: u32, h: u32) -> usize {
        if self.se30 {
            return 1;
        }
        Depth::ALL
            .iter()
            .take_while(|d| {
                mac_core::colorfb::vram_required(w, h, **d) <= self.frame_room()
                    && mac_core::colorfb::row_fits(w, **d)
            })
            .count()
    }

    /// The depth of depth mode `mode` (`$80`..) on a screen of this size.
    fn depth_of_mode(&self, w: u32, h: u32, mode: u16) -> Option<Depth> {
        let di = usize::from(mode.checked_sub(0x80)?);
        (di < self.depths_for(w, h)).then(|| Depth::ALL[di])
    }

    /// The depth mode shown now.
    fn depth_mode(&self) -> u16 {
        0x80 + Depth::ALL
            .iter()
            .position(|d| *d == self.depth)
            .unwrap_or(0) as u16
    }

    /// A Control (`status` false) or Status call of the 68k driver that the
    /// driver's own code does not answer: the csParam record's first 32
    /// bytes are in the mailbox, and what the call changes goes back there
    /// (`OUT_LEN` bytes) with a result code. Returns the result.
    ///
    /// Display modes are the monitor settings ([`VideoCard::display_ids`]);
    /// depth modes are `$80` (1 bit) to `$85` (millions). `cscSwitchMode`
    /// changes the screen's size and depth at once, with the frame buffer
    /// where it was, which is how the Display Manager changes resolution
    /// without a restart.
    pub fn driver_call(&mut self, status: bool, code: u8) -> i16 {
        const NO_ERR: i16 = 0;
        const CONTROL_ERR: i16 = -17;
        const STATUS_ERR: i16 = -18;
        const PARAM_ERR: i16 = -50;
        /// `kDisplayModeIDCurrent`, `...FindFirstResolution`,
        /// `...NoMoreResolutions`.
        const CURRENT: u32 = 0;
        const FIND_FIRST: u32 = 0xFFFF_FFFE;
        const NO_MORE: u32 = 0xFFFF_FFFD;
        let mut p = [0u8; 32];
        p.copy_from_slice(&self.mbox[..32]);
        let r16 = |p: &[u8; 32], i: usize| u16::from_be_bytes([p[i], p[i + 1]]);
        let r32 = |p: &[u8; 32], i: usize| u32::from_be_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
        fn w16(p: &mut [u8; 32], i: usize, v: u16) {
            p[i..i + 2].copy_from_slice(&v.to_be_bytes());
        }
        fn w32(p: &mut [u8; 32], i: usize, v: u32) {
            p[i..i + 4].copy_from_slice(&v.to_be_bytes());
        }
        let base = self.frame_base();
        let mut aux: Option<(u32, Vec<u8>)> = None;
        let mut slot_id = 0u8;
        let (result, out_len) = match (status, code) {
            // ---- Control
            // cscSetInterrupt: 0 enables the blanking interrupt.
            (false, 7) => {
                self.irq_enable = p[0] == 0;
                (NO_ERR, 0)
            }
            // cscSwitchMode, VDSwitchInfoRec: csMode, csData (the display
            // mode), csPage, csBaseAddr.
            (false, 10) => {
                let (mode, id, page) = (r16(&p, 0), r32(&p, 2), r16(&p, 6));
                let target = self
                    .display_size(id)
                    .and_then(|(w, h)| Some((w, h, self.depth_of_mode(w, h, mode)?)));
                match target {
                    Some((w, h, depth)) if page == 0 => {
                        if !self.sizes.is_empty() {
                            self.native = Some((w, h));
                        }
                        self.width = w;
                        self.height = h;
                        if depth != self.depth && depth.indexed() {
                            self.clut = default_clut(depth);
                        }
                        self.depth = depth;
                        self.switches += 1;
                        slot_id = id as u8;
                        w32(&mut p, 8, base);
                        (NO_ERR, 12)
                    }
                    _ => (PARAM_ERR, 0),
                }
            }
            // cscSetSync.
            (false, 11) => (NO_ERR, 0),
            // cscSavePreferredConfiguration: csMode, csData. The setting the
            // card starts with from now on (as SetDefaultMode).
            (false, 16) => {
                let id = r32(&p, 2);
                match u8::try_from(id) {
                    Ok(sp_id) if self.display_size(id).is_some() => {
                        self.set_default(sp_id);
                        (NO_ERR, 0)
                    }
                    _ => (PARAM_ERR, 0),
                }
            }
            (false, _) => (CONTROL_ERR, 0),
            // ---- Status
            // cscGetGray: colours are shown as they are set.
            (true, 6) => {
                p[0] = 0;
                (NO_ERR, 1)
            }
            // cscGetInterrupt: 0 while the blanking interrupt is enabled.
            (true, 7) => {
                p[0] = u8::from(!self.irq_enable);
                (NO_ERR, 1)
            }
            // cscGetCurMode, VDSwitchInfoRec.
            (true, 10) => {
                w16(&mut p, 0, self.depth_mode());
                w32(&mut p, 2, self.display_id());
                w16(&mut p, 6, 0);
                w32(&mut p, 8, base);
                (NO_ERR, 12)
            }
            // cscGetSync.
            (true, 11) => {
                p[0] = 0;
                p[1] = 0;
                (NO_ERR, 2)
            }
            // cscGetConnection, VDDisplayConnectInfoRec: a VGA display, all
            // modes valid and safe.
            (true, 12) => {
                w16(&mut p, 0, 10);
                w16(&mut p, 2, 0);
                w32(&mut p, 4, 3);
                w32(&mut p, 8, 0);
                w32(&mut p, 12, 0);
                (NO_ERR, 16)
            }
            // cscGetModeTiming, VDTimingInfoRec: csTimingMode in;
            // csTimingFormat ('decl'), csTimingData (one timing for every
            // mode), csTimingFlags (valid, safe; default for the setting
            // the card starts with).
            (true, 13) => {
                let id = r32(&p, 0);
                if self.display_size(id).is_none() {
                    (PARAM_ERR, 0)
                } else {
                    w32(&mut p, 8, u32::from_be_bytes(*b"decl"));
                    w32(&mut p, 12, 42);
                    w32(&mut p, 16, if id == self.default_id() { 7 } else { 3 });
                    (NO_ERR, 20)
                }
            }
            // cscGetModeBaseAddress, VDBaseAddressInfoRec.
            (true, 14) => {
                w32(&mut p, 4, base);
                w32(&mut p, 10, base);
                (NO_ERR, 14)
            }
            // cscGetPreferredConfiguration: csMode, csData.
            (true, 16) => {
                w16(&mut p, 0, self.depth_mode());
                w32(&mut p, 2, self.default_id());
                (NO_ERR, 6)
            }
            // cscGetNextResolution, VDResolutionInfoRec:
            // csPreviousDisplayModeID in; csDisplayModeID,
            // csHorizontalPixels, csVerticalLines, csRefreshRate (fixed
            // point), csMaxDepthMode out.
            (true, 17) => {
                let ids = self.display_ids();
                let first = match r32(&p, 0) {
                    CURRENT => Some(self.display_id()),
                    FIND_FIRST => Some(ids.start),
                    prev if ids.contains(&prev) => Some(prev + 1),
                    _ => None,
                };
                match first {
                    None => (PARAM_ERR, 0),
                    Some(first) => {
                        let next = (first..ids.end).find_map(|id| {
                            let (w, h) = self.display_size(id)?;
                            let depths = self.depths_for(w, h);
                            (depths > 0).then_some((id, w, h, depths))
                        });
                        match next {
                            Some((id, w, h, depths)) => {
                                w32(&mut p, 4, id);
                                w32(&mut p, 8, w);
                                w32(&mut p, 12, h);
                                w32(&mut p, 16, 60 << 16);
                                w16(&mut p, 20, 0x80 + depths as u16 - 1);
                                w32(&mut p, 22, 0);
                                (NO_ERR, 26)
                            }
                            None => {
                                w32(&mut p, 4, NO_MORE);
                                (NO_ERR, 8)
                            }
                        }
                    }
                }
            }
            // cscGetVideoParameters, VDVideoParametersInfoRec:
            // csDisplayModeID, csDepthMode, csVPBlockPtr in; the VPBlock,
            // csPageCount, csDeviceType out.
            (true, 18) => {
                let (id, mode, vp) = (r32(&p, 0), r16(&p, 4), r32(&p, 6));
                let target = self
                    .display_size(id)
                    .and_then(|(w, h)| Some((w, h, self.depth_of_mode(w, h, mode)?)));
                match target {
                    Some((w, h, depth)) => {
                        aux = Some((vp, vp_block(self.base_offset(), w, h, depth)[4..].to_vec()));
                        w32(&mut p, 10, 1);
                        w32(&mut p, 14, if depth.indexed() { 0 } else { 2 });
                        (NO_ERR, 18)
                    }
                    None => (PARAM_ERR, 0),
                }
            }
            (true, _) => (STATUS_ERR, 0),
        };
        self.mbox[..32].copy_from_slice(&p);
        let at = |r: u32| (r - vreg::MBOX) as usize;
        self.mbox[at(vreg::OUT_LEN)] = out_len;
        self.mbox[at(vreg::SLOT_ID)] = slot_id;
        self.mbox[at(vreg::RESULT)..][..2].copy_from_slice(&result.to_be_bytes());
        let (ptr, block) = aux.unwrap_or_default();
        self.mbox[at(vreg::AUX_LEN)] = block.len() as u8;
        self.mbox[at(vreg::AUX_PTR)..][..4].copy_from_slice(&ptr.to_be_bytes());
        self.mbox[at(vreg::AUX)..][..block.len()].copy_from_slice(&block);
        if self.calls.len() < 4096 {
            self.calls.push((status, code, result));
        }
        result
    }

    /// Switch resolution and depth; false when the VRAM cannot hold it.
    pub fn set_mode(&mut self, width: u32, height: u32, depth: Depth) -> bool {
        let known = match self.native {
            Some(size) => size == (width, height),
            None => mac_core::colorfb::MODES.contains(&(width, height)),
        };
        if !known
            || (self.se30 && depth != Depth::Bpp1)
            || !mac_core::colorfb::row_fits(width, depth)
            || max_depth(width, height, self.frame_room()).is_none_or(|m| {
                mac_core::colorfb::vram_required(width, height, depth)
                    > mac_core::colorfb::vram_required(width, height, m)
            })
        {
            return false;
        }
        self.width = width;
        self.height = height;
        self.depth = depth;
        if depth.indexed() {
            self.clut = default_clut(depth);
        }
        true
    }

    /// Video RAM size in KB.
    pub fn vram_kb(&self) -> usize {
        self.vram.len() / 1024
    }

    /// The card's state as bytes: VRAM size, resolution, depth index, CLUT
    /// index and phase, VBL flag, the 256-entry CLUT, then the video RAM.
    pub fn state_bytes(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(32 + 768 + self.vram.len());
        for v in [self.vram.len() as u32, self.width, self.height] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        let di = Depth::ALL
            .iter()
            .position(|d| *d == self.depth)
            .unwrap_or(0);
        o.extend_from_slice(&[
            di as u8,
            self.clut_index,
            self.clut_phase,
            u8::from(self.vbl)
                | u8::from(self.irq_enable) << 1
                | u8::from(self.native.is_some()) << 2
                | u8::from(self.se30) << 3
                | u8::from(self.alt_page) << 4
                | u8::from(self.std_frame) << 5,
        ]);
        o.extend(self.clut.iter().flatten());
        o.extend_from_slice(&self.vram);
        // A card with monitor settings: the size it starts with next time.
        if let Some((w, h)) = self.selected_size() {
            o.extend_from_slice(&w.to_le_bytes());
            o.extend_from_slice(&h.to_le_bytes());
        }
        o
    }

    /// A card rebuilt from [`VideoCard::state_bytes`]; `None` when the bytes
    /// do not fit (a different size or a damaged state).
    pub fn from_state(b: &[u8]) -> Option<VideoCard> {
        let word = |i: usize| -> Option<u32> {
            Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
        };
        let (len, w, h) = (word(0)? as usize, word(4)?, word(8)?);
        let head = 16 + 768;
        let se30 = b.get(15).is_some_and(|f| f & 8 != 0);
        if se30 && len != SE30_VRAM {
            return None;
        }
        if (len < 256 * 1024 && !se30)
            || len % 1024 != 0
            || !matches!(b.len() - head.min(b.len()), n if n == len || n == len + 8)
        {
            return None;
        }
        let mut c = if se30 {
            VideoCard::se30()
        } else if b[15] & 4 != 0 {
            VideoCard::with_resolution(len / 1024, w, h)?
        } else {
            VideoCard::new(len / 1024)
        };
        if b[15] & 32 != 0 && !c.std_frame {
            c = c.in_standard_space();
        }
        let depth = *Depth::ALL.get(usize::from(b[12]))?;
        if !c.set_mode(w, h, depth) {
            return None;
        }
        c.clut_index = b[13];
        c.clut_phase = b[14] % 3;
        c.vbl = b[15] & 1 != 0;
        c.irq_enable = b[15] & 2 != 0;
        c.alt_page = b[15] & 16 != 0;
        for (i, e) in c.clut.iter_mut().enumerate() {
            e.copy_from_slice(&b[16 + i * 3..19 + i * 3]);
        }
        c.vram.copy_from_slice(&b[head..head + len]);
        if let (Some(sw), Some(sh)) = (word(head + len), word(head + len + 4)) {
            if !c.sizes.contains(&(sw, sh)) && mac_core::colorfb::screen_size_ok(sw, sh) {
                c.sizes.push((sw, sh));
            }
            if let Some(i) = c.sizes.iter().position(|&s| s == (sw, sh)) {
                c.selected = i;
            }
            let chosen = c.selected;
            c.open_at_start(chosen);
        }
        Some(c)
    }

    pub fn vram_mut(&mut self) -> &mut [u8] {
        &mut self.vram
    }

    pub fn clut(&self) -> &Clut {
        &self.clut
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// A video parameter block (VPBlock) as a mode sResource holds it: its
/// length (46, counted in), then the base offset, row bytes, bounds,
/// version, pack type and size, resolution (72 dpi), pixel type (0 chunky,
/// 16 direct), pixel size, component count and size, plane bytes.
fn vp_block(base_offset: u32, w: u32, h: u32, depth: Depth) -> Vec<u8> {
    let direct = !depth.indexed();
    let bits = depth.storage_bits() as u16;
    let mut vp = Vec::with_capacity(46);
    vp.extend_from_slice(&46u32.to_be_bytes());
    vp.extend_from_slice(&base_offset.to_be_bytes());
    vp.extend_from_slice(&(row_bytes(w, depth) as u16).to_be_bytes());
    // vpVersion 0. InitGDevice copies it into the screen's pixel map as
    // pmVersion, and NewPixMap copies that pixel map: with 4 (baseAddr32Bit)
    // every pixel map made from the screen's claimed a 32-bit clean base
    // address, and QuickDraw read a 24-bit pointer (a locked handle's, flag
    // bits in its top byte) in 32-bit mode. That QuickDraw draws to the
    // screen in 32-bit mode comes from sRsrc_Flags' f32BitMode instead
    // (gdFlags bit 8).
    for v in [0u16, 0, h as u16, w as u16, VP_VERSION, 0] {
        vp.extend_from_slice(&v.to_be_bytes());
    }
    vp.extend_from_slice(&0u32.to_be_bytes()); // vpPackSize
    vp.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    vp.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    let (ptype, ccount, csize) = if direct {
        (16u16, 3u16, if bits == 16 { 5u16 } else { 8 })
    } else {
        (0, 1, bits)
    };
    for v in [ptype, bits, ccount, csize] {
        vp.extend_from_slice(&v.to_be_bytes());
    }
    vp.extend_from_slice(&0u32.to_be_bytes()); // vpPlaneBytes
    vp
}

/// `vpVersion` of every mode (see `vp_block`).
const VP_VERSION: u16 = 0;

/// The board's name in its Declaration ROM.
pub const BOARD_NAME: &str = "Anubus Virtual Display";

impl NubusCard for VideoCard {
    fn name(&self) -> &str {
        if self.se30 {
            SE30_BOARD_NAME
        } else {
            BOARD_NAME
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn rom(&self) -> &[u8] {
        &self.rom
    }

    fn kind(&self) -> &'static str {
        if self.se30 {
            SE30_VIDEO_KIND
        } else {
            "anubus-gfx"
        }
    }

    fn save_state(&self) -> Vec<u8> {
        self.state_bytes()
    }

    fn vblank(&mut self) {
        self.vbl = true;
    }

    fn set_slot(&mut self, slot: u8) {
        self.slot = slot;
        self.rom = self.declaration_rom();
    }

    fn reset(&mut self) {
        // A card left interrupting by the last session would interrupt the
        // new one before its driver has a handler.
        self.irq_enable = false;
        self.vbl = false;
        self.opens = 0;
    }

    fn super_ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.vram)
    }

    /// Video RAM only (as `read8` maps it); the registers are not read.
    fn peek8(&self, space: Space, off: u32) -> Option<u8> {
        let off = match space {
            Space::Standard if off & 0xF_FFFF < vreg::BASE => off & 0xF_FFFF,
            Space::Standard => return None,
            Space::Super => off,
        };
        self.vram.get(off as usize).copied()
    }

    fn slot_scan(&mut self) {
        if !self.sizes.is_empty() && self.opened != self.selected {
            self.open_at_start(self.selected);
        }
    }

    fn irq(&self) -> bool {
        self.vbl && self.irq_enable
    }

    fn read8(&mut self, space: Space, off: u32) -> Option<u8> {
        // In standard slot space the card shows its first megabyte repeatedly
        // (the 32-bit Slot Manager hands the driver a base inside the slot
        // window, the 24-bit one the slot's low megabyte).
        let off = if space == Space::Standard {
            off & 0xF_FFFF
        } else {
            off
        };
        if space == Space::Super {
            return self.vram.get(off as usize).copied();
        }
        match off {
            o if o < vreg::BASE && (o as usize) < self.vram.len() => Some(self.vram[o as usize]),
            vreg::CLUT_INDEX => Some(self.clut_index),
            // Reading the data register returns red, green, blue of the selected
            // entry in turn (then the index advances), like writing it.
            vreg::CLUT_DATA => {
                let v = self.clut[usize::from(self.clut_index)][usize::from(self.clut_phase)];
                self.clut_phase += 1;
                if self.clut_phase == 3 {
                    self.clut_phase = 0;
                    self.clut_index = self.clut_index.wrapping_add(1);
                }
                Some(v)
            }
            vreg::DEPTH => Some(self.depth.storage_bits().min(24) as u8),
            vreg::RES if self.native.is_some() => Some(1),
            vreg::RES => mac_core::colorfb::MODES
                .iter()
                .position(|&m| m == (self.width, self.height))
                .map(|i| i as u8),
            vreg::VBL => Some(u8::from(std::mem::take(&mut self.vbl))),
            vreg::IRQ_ENABLE => Some(u8::from(self.irq_enable)),
            o if (vreg::BLT_DST_X..=vreg::BLT_ORIGIN_Y).contains(&o) => {
                Some(self.blt[(o - vreg::BLT_DST_X) as usize])
            }
            o if (vreg::MBOX..vreg::MBOX_END).contains(&o) => {
                Some(self.mbox[(o - vreg::MBOX) as usize])
            }
            vreg::DEFAULT => Some(self.start_id().unwrap_or(0x80)),
            o if (vreg::FRAME_BASE..vreg::FRAME_BASE + 4).contains(&o) => {
                Some(self.frame_base().to_be_bytes()[(o - vreg::FRAME_BASE) as usize])
            }
            o if (vreg::FRAME_BASE_24..vreg::FRAME_BASE_24 + 4).contains(&o) => {
                Some(self.frame_base_24().to_be_bytes()[(o - vreg::FRAME_BASE_24) as usize])
            }
            _ => None,
        }
    }

    fn write8(&mut self, space: Space, off: u32, v: u8) -> bool {
        let off = if space == Space::Standard {
            off & 0xF_FFFF
        } else {
            off
        };
        if space == Space::Super || off < vreg::BASE {
            self.vram_writes += 1;
        } else {
            self.reg_writes += 1;
            if self.reg_log.len() < 64 {
                self.reg_log.push((off - vreg::BASE, v));
            }
        }
        if space == Space::Super {
            return self.vram.get_mut(off as usize).map(|b| *b = v).is_some();
        }
        match off {
            o if o < vreg::BASE && (o as usize) < self.vram.len() => {
                self.vram[o as usize] = v;
                true
            }
            vreg::CLUT_INDEX => {
                self.clut_index = v;
                self.clut_phase = 0;
                true
            }
            vreg::CLUT_DATA => {
                self.clut[usize::from(self.clut_index)][usize::from(self.clut_phase)] = v;
                self.clut_phase += 1;
                if self.clut_phase == 3 {
                    self.clut_phase = 0;
                    self.clut_index = self.clut_index.wrapping_add(1);
                }
                true
            }
            vreg::DEPTH => Depth::from_bits(u32::from(v))
                .is_some_and(|d| self.set_mode(self.width, self.height, d)),
            // A fixed screen keeps its size: every mode ID is one of its depths.
            vreg::RES if self.native.is_some() => true,
            vreg::RES => mac_core::colorfb::MODES
                .get(usize::from(v))
                .is_some_and(|&(w, h)| self.set_mode(w, h, self.depth)),
            vreg::IRQ_ENABLE => {
                self.irq_enable = v & 1 != 0;
                true
            }
            vreg::ACTIVE => {
                self.opens += 1;
                self.activate(v);
                true
            }
            vreg::DEFAULT => self.set_default(v),
            vreg::CALL => {
                self.driver_call(v & 0x80 != 0, v & 0x7F);
                true
            }
            o if (vreg::MBOX..vreg::MBOX + 32).contains(&o) => {
                self.mbox[(o - vreg::MBOX) as usize] = v;
                true
            }
            vreg::BLT_STATUS => true,
            o if (vreg::BLT_DST_X..=vreg::BLT_ORIGIN_Y).contains(&o) => {
                self.blt[(o - vreg::BLT_DST_X) as usize] = v;
                if o == vreg::BLT_COMMAND {
                    self.run_blit(v);
                }
                true
            }
            _ => false,
        }
    }

    fn color_frame(&self) -> Option<ColorFrame<'_>> {
        Some(ColorFrame {
            width: self.width,
            height: self.height,
            depth: self.depth,
            stride: row_bytes(self.width, self.depth),
            vram: &self.vram[self.frame_start()..],
            clut: &self.clut,
        })
    }
}

#[cfg(test)]
mod tests;
