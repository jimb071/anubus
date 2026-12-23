//! The Radeon 7500's expansion ROM, made here (no ATI ROM is used): an
//! Open Firmware image whose FCode builds the card's node and drives its
//! screen in Open Firmware.
//!
//! The node: `name` `ATY,Rage6`, `compatible` `ATY,Rage6ag` and
//! `ATY,Rage6` (the name ATI's Mac OS driver for its AGP Radeon carries in
//! `ATIDriverUpdate`, which Mac OS 9.2.2 and Mac OS X 10.2 match against
//! the node's name and compatible list), `device_type` `display`, `model`,
//! `reg` (configuration space, the frame-buffer BAR, the register BAR),
//! `AAPL,slot-name` `AGP`, the monitor's `EDID`, and the boot mode's
//! `width`, `height`, `linebytes` and `depth` (`address` is added when the
//! screen opens), `ATY,MEM`, and `AGP_Address_Block` (the AGP aperture the
//! card asks for; Mac OS 9 sizes its GART from it).
//!
//! The screen: `open` (through `is-install`) maps both BARs, programs the
//! CRTC for 640x480 at 8 bits a pixel at the start of video RAM, loads the
//! Mac OS's standard 256-colour palette and installs the `fb8` terminal;
//! `color!`, `color@` and `set-colors` reach the palette. Open Firmware
//! draws its banner and prompt there, and Mac OS X's BootX finds the frame
//! buffer the same way it does on Apple's own cards.

use crate::rage128::{radeon, reg};

/// The ROM's size.
pub const ROM_BYTES: usize = 0x2000;
/// The node's name, and what `compatible` lists.
pub const NAME: &str = "ATY,Rage6";
pub const COMPATIBLE: [&str; 2] = ["ATY,Rage6ag", "ATY,Rage6"];
/// `AGP_Address_Block`: the AGP aperture the card asks Mac OS 9 for, 32 MB
/// (what the `uni-north-agp` driver gives the Rage 128s it knows).
pub const AGP_ADDRESS_BLOCK: u32 = 32 << 20;
/// The PCI class: a VGA-compatible display controller.
pub const CLASS: u32 = 0x03_0000;
/// The mode the FCode sets: width, height (8 bits a pixel; the pitch is
/// the width).
pub const BOOT_MODE: (u32, u32) = (640, 480);

/// FCode tokens (IEEE 1275).
mod tok {
    pub const B_BRANCH_OFFSET: usize = 2;
    pub const B_LIT: u16 = 0x10;
    pub const B_TICK: u16 = 0x11;
    pub const B_STRING: u16 = 0x12;
    pub const B_LOOP: u16 = 0x15;
    pub const I: u16 = 0x19;
    pub const B_QDO: u16 = 0x18;
    pub const PLUS: u16 = 0x1E;
    pub const TIMES: u16 = 0x20;
    pub const DIV: u16 = 0x21;
    pub const AND: u16 = 0x23;
    pub const OR: u16 = 0x24;
    pub const LSHIFT: u16 = 0x27;
    pub const RSHIFT: u16 = 0x28;
    pub const TO_R: u16 = 0x30;
    pub const R_FROM: u16 = 0x31;
    pub const DROP: u16 = 0x46;
    pub const DUP: u16 = 0x47;
    pub const OVER: u16 = 0x48;
    pub const SWAP: u16 = 0x49;
    pub const ROLL: u16 = 0x4F;
    pub const C_FETCH: u16 = 0x71;
    pub const MOVE: u16 = 0x78;
    pub const FILL: u16 = 0x79;
    pub const ZERO: u16 = 0xA5;
    pub const NEW_TOKEN: u16 = 0xB5;
    pub const B_COLON: u16 = 0xB7;
    pub const B_VALUE: u16 = 0xB8;
    pub const B_SEMI: u16 = 0xC2;
    pub const B_TO: u16 = 0xC3;
    pub const EXTERNAL_TOKEN: u16 = 0xCA;
    pub const MY_ADDRESS: u16 = 0x102;
    pub const MY_SPACE: u16 = 0x103;
    pub const PROPERTY: u16 = 0x110;
    pub const ENCODE_INT: u16 = 0x111;
    pub const ENCODE_PLUS: u16 = 0x112;
    pub const ENCODE_PHYS: u16 = 0x113;
    pub const ENCODE_STRING: u16 = 0x114;
    pub const ENCODE_BYTES: u16 = 0x115;
    pub const DEVICE_TYPE: u16 = 0x11A;
    pub const IS_INSTALL: u16 = 0x11C;
    pub const FRAME_BUFFER_ADR: u16 = 0x162;
    pub const DEFAULT_FONT: u16 = 0x16A;
    pub const SET_FONT: u16 = 0x16B;
    pub const CHAR_HEIGHT: u16 = 0x16C;
    pub const CHAR_WIDTH: u16 = 0x16D;
    pub const FB8_INSTALL: u16 = 0x18B;
    pub const DEVICE_NAME: u16 = 0x201;
    pub const CALL_PARENT: u16 = 0x209;
    pub const RL_FETCH: u16 = 0x234;
    pub const RL_STORE: u16 = 0x235;
    pub const END0: u8 = 0x00;
}

/// An FCode program being assembled (offsets are 16 bits: the image's
/// header is `start1`).
struct Fcode {
    b: Vec<u8>,
    next_token: u16,
}

impl Fcode {
    fn new() -> Fcode {
        Fcode {
            b: Vec::new(),
            next_token: 0x800,
        }
    }

    fn t(&mut self, token: u16) -> &mut Self {
        if token > 0xFF {
            self.b.extend_from_slice(&token.to_be_bytes());
        } else {
            self.b.push(token as u8);
        }
        self
    }

    fn lit(&mut self, v: u32) -> &mut Self {
        self.t(tok::B_LIT);
        self.b.extend_from_slice(&v.to_be_bytes());
        self
    }

    fn string(&mut self, s: &[u8]) -> &mut Self {
        assert!(s.len() < 256, "an FCode string holds 255 bytes");
        self.t(tok::B_STRING);
        self.b.push(s.len() as u8);
        self.b.extend_from_slice(s);
        self
    }

    /// `" name" property` with what is on the stack.
    fn property(&mut self, name: &str) -> &mut Self {
        self.string(name.as_bytes()).t(tok::PROPERTY)
    }

    fn int_property(&mut self, name: &str, v: u32) -> &mut Self {
        self.lit(v).t(tok::ENCODE_INT).property(name)
    }

    fn string_property(&mut self, name: &str, v: &str) -> &mut Self {
        self.string(v.as_bytes())
            .t(tok::ENCODE_STRING)
            .property(name)
    }

    fn token_number(&mut self) -> u16 {
        let n = self.next_token;
        self.next_token += 1;
        self.b.extend_from_slice(&n.to_be_bytes());
        n
    }

    /// A headerless definition: `new-token` and `b(:)`; returns its token.
    fn colon(&mut self) -> u16 {
        self.t(tok::NEW_TOKEN);
        let n = self.token_number();
        self.t(tok::B_COLON);
        n
    }

    /// A method by name (`external-token`) and `b(:)`.
    fn method(&mut self, name: &str) -> u16 {
        self.t(tok::EXTERNAL_TOKEN);
        self.b.push(name.len() as u8);
        self.b.extend_from_slice(name.as_bytes());
        let n = self.token_number();
        self.t(tok::B_COLON);
        n
    }

    fn semi(&mut self) -> &mut Self {
        self.t(tok::B_SEMI)
    }

    /// `0 value` (headerless); returns its token.
    fn value(&mut self) -> u16 {
        self.t(tok::ZERO).t(tok::NEW_TOKEN);
        let n = self.token_number();
        self.t(tok::B_VALUE);
        n
    }

    fn to(&mut self, value: u16) -> &mut Self {
        self.t(tok::B_TO);
        self.b.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// `b(?do)` with its offset to be resolved by [`Fcode::end_loop`].
    fn begin_qdo(&mut self) -> usize {
        self.t(tok::B_QDO);
        let at = self.b.len();
        self.b.extend_from_slice(&[0, 0]);
        at
    }

    /// `b(loop)` back to the body after `do_at`'s offset; and the
    /// `b(?do)`'s offset past the loop. (Offsets count from the offset's
    /// own first byte.)
    fn end_loop(&mut self, do_at: usize) {
        self.t(tok::B_LOOP);
        let at = self.b.len();
        let back = (do_at + tok::B_BRANCH_OFFSET) as i64 - at as i64;
        self.b.extend_from_slice(&(back as i16).to_be_bytes());
        let past = (self.b.len() - do_at) as i16;
        self.b[do_at..do_at + 2].copy_from_slice(&past.to_be_bytes());
    }
}

/// The Mac OS's standard 256-colour palette: a 6x6x6 cube without its
/// black (`FF` down to `00` in steps of `33`, red slowest; entry 0 white),
/// then ten steps each of red, green, blue and grey without the cube's
/// levels, and black last.
pub fn mac_clut() -> [[u8; 3]; 256] {
    let mut c = [[0u8; 3]; 256];
    for (i, e) in c.iter_mut().enumerate().take(215) {
        let k = |n: usize| 0xFF - 0x33 * n as u8;
        *e = [k(i / 36), k(i / 6 % 6), k(i % 6)];
    }
    const RAMP: [u8; 10] = [0xEE, 0xDD, 0xBB, 0xAA, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    for (n, &v) in RAMP.iter().enumerate() {
        c[215 + n] = [v, 0, 0];
        c[225 + n] = [0, v, 0];
        c[235 + n] = [0, 0, v];
        c[245 + n] = [v, v, v];
    }
    c[255] = [0, 0, 0];
    c
}

/// The FCode program for a monitor whose EDID is `edid` (empty: no
/// `EDID` property).
pub fn fcode(edid: &[u8]) -> Vec<u8> {
    let mut f = Fcode::new();
    let (w, h) = BOOT_MODE;

    // The node.
    f.string(NAME.as_bytes()).t(tok::DEVICE_NAME);
    f.string(b"display").t(tok::DEVICE_TYPE);
    for (i, c) in COMPATIBLE.iter().enumerate() {
        f.string(c.as_bytes()).t(tok::ENCODE_STRING);
        if i > 0 {
            f.t(tok::ENCODE_PLUS);
        }
    }
    f.property("compatible");
    f.string_property("model", "ATY,RV200");
    f.string_property("AAPL,slot-name", "AGP");
    // reg: the configuration space, then the frame buffer (prefetchable
    // memory, BAR 0x10) and the registers (memory, BAR 0x18).
    f.t(tok::MY_ADDRESS).t(tok::MY_SPACE).t(tok::ENCODE_PHYS);
    for _ in 0..2 {
        f.t(tok::ZERO).t(tok::ENCODE_INT).t(tok::ENCODE_PLUS);
    }
    for (space, size) in [
        (0x4200_0010u32, radeon::FB_WINDOW),
        (0x0200_0018, radeon::MMIO_SIZE),
    ] {
        f.t(tok::MY_ADDRESS).t(tok::MY_SPACE).lit(space).t(tok::OR);
        f.t(tok::ENCODE_PHYS).t(tok::ENCODE_PLUS);
        f.t(tok::ZERO).t(tok::ENCODE_INT).t(tok::ENCODE_PLUS);
        f.lit(size).t(tok::ENCODE_INT).t(tok::ENCODE_PLUS);
    }
    f.property("reg");
    if !edid.is_empty() {
        for (i, chunk) in edid.chunks(255).enumerate() {
            f.string(chunk).t(tok::ENCODE_BYTES);
            if i > 0 {
                f.t(tok::ENCODE_PLUS);
            }
        }
        f.property("EDID");
    }
    f.int_property("width", w);
    f.int_property("height", h);
    f.int_property("linebytes", w);
    f.int_property("depth", 8);
    f.int_property("ATY,MEM", radeon::VRAM_BYTES as u32);
    // The AGP aperture the card asks for. Mac OS 9's `uni-north-agp`
    // driver sizes the GART from it (ATI's own FCode sets it; without it
    // the driver allocates no GART and AGPLib has no memory to give).
    f.int_property("AGP_Address_Block", AGP_ADDRESS_BLOCK);

    // Where the BARs are mapped.
    let regs = f.value();
    let fb = f.value();

    // reg! ( v offset -- ) and reg@ ( offset -- v ): Apple's `rl!` and
    // `rl@` already store and load PCI registers little-endian.
    let reg_store = f.colon();
    f.t(regs).t(tok::PLUS).t(tok::RL_STORE).semi();
    let reg_fetch = f.colon();
    f.t(regs).t(tok::PLUS).t(tok::RL_FETCH).semi();

    // set-colors ( adr index #indices -- ): entries of three bytes.
    let set_colors = f.method("set-colors");
    f.t(tok::SWAP).lit(reg::PALETTE_INDEX).t(reg_store);
    f.t(tok::ZERO);
    let lp = f.begin_qdo();
    // ( adr ) r<<16 | g<<8 | b
    f.t(tok::DUP).t(tok::C_FETCH).lit(16).t(tok::LSHIFT);
    f.t(tok::OVER)
        .lit(1)
        .t(tok::PLUS)
        .t(tok::C_FETCH)
        .lit(8)
        .t(tok::LSHIFT);
    f.t(tok::OR);
    f.t(tok::OVER)
        .lit(2)
        .t(tok::PLUS)
        .t(tok::C_FETCH)
        .t(tok::OR);
    f.lit(reg::PALETTE_DATA).t(reg_store);
    f.lit(3).t(tok::PLUS);
    f.end_loop(lp);
    f.t(tok::DROP).semi();

    // color! ( r g b index -- )
    f.method("color!");
    f.lit(reg::PALETTE_INDEX).t(reg_store);
    f.t(tok::SWAP).lit(8).t(tok::LSHIFT).t(tok::OR);
    f.t(tok::SWAP).lit(16).t(tok::LSHIFT).t(tok::OR);
    f.lit(reg::PALETTE_DATA).t(reg_store).semi();

    // color@ ( index -- r g b )
    f.method("color@");
    f.t(tok::DUP).lit(16).t(tok::LSHIFT).t(tok::OR);
    f.lit(reg::PALETTE_INDEX).t(reg_store);
    f.lit(reg::PALETTE_DATA).t(reg_fetch);
    f.t(tok::DUP).lit(16).t(tok::RSHIFT).lit(0xFF).t(tok::AND);
    f.t(tok::SWAP)
        .t(tok::DUP)
        .lit(8)
        .t(tok::RSHIFT)
        .lit(0xFF)
        .t(tok::AND);
    f.t(tok::SWAP).lit(0xFF).t(tok::AND).semi();

    // The rectangle methods Open Firmware's start-up screen uses (8 bits a
    // pixel, the pitch the width): fill-rectangle ( colour x y w h -- ),
    // draw-rectangle ( adr x y w h -- ), read-rectangle ( adr x y w h -- ).
    let (rc, rx, ry, rw) = (f.value(), f.value(), f.value(), f.value());
    // ( x y w h ) -> ( h ), the rest in the values; then the row address
    // of row i, and the source row of a rectangle in memory.
    let args = |f: &mut Fcode| {
        f.t(tok::TO_R).to(rw).to(ry).to(rx).to(rc).t(tok::R_FROM);
    };
    let screen_row = |f: &mut Fcode| {
        f.t(fb)
            .t(ry)
            .t(tok::I)
            .t(tok::PLUS)
            .lit(w)
            .t(tok::TIMES)
            .t(tok::PLUS);
        f.t(rx).t(tok::PLUS);
    };
    let memory_row = |f: &mut Fcode| {
        f.t(rc).t(tok::I).t(rw).t(tok::TIMES).t(tok::PLUS);
    };
    f.method("fill-rectangle");
    args(&mut f);
    f.t(tok::ZERO);
    let lp = f.begin_qdo();
    screen_row(&mut f);
    f.t(rw).t(rc).t(tok::FILL);
    f.end_loop(lp);
    f.semi();
    f.method("draw-rectangle");
    args(&mut f);
    f.t(tok::ZERO);
    let lp = f.begin_qdo();
    memory_row(&mut f);
    screen_row(&mut f);
    f.t(rw).t(tok::MOVE);
    f.end_loop(lp);
    f.semi();
    f.method("read-rectangle");
    args(&mut f);
    f.t(tok::ZERO);
    let lp = f.begin_qdo();
    screen_row(&mut f);
    memory_row(&mut f);
    f.t(rw).t(tok::MOVE);
    f.end_loop(lp);
    f.semi();
    f.method("dimensions");
    f.lit(w).lit(h).semi();

    // The palette, in three-byte entries, 85 to a string.
    let clut: Vec<u8> = mac_clut().iter().flatten().copied().collect();
    let load_clut = f.colon();
    for (n, chunk) in clut.chunks(255).enumerate() {
        f.string(chunk);
        // ( adr len ) -> ( adr index #indices )
        f.t(tok::DROP)
            .lit(85 * n as u32)
            .lit((chunk.len() / 3) as u32);
        f.t(set_colors);
    }
    f.semi();

    // map ( phys.hi size -- virt ): a BAR of this function.
    let map = f.colon();
    f.t(tok::SWAP).t(tok::MY_SPACE).t(tok::OR);
    // ( size phys.hi ) -> ( size 0 0 phys.hi ) -> ( 0 0 phys.hi size )
    f.t(tok::TO_R).t(tok::ZERO).t(tok::ZERO).t(tok::R_FROM);
    f.lit(3).t(tok::ROLL);
    f.string(b"map-in").t(tok::CALL_PARENT).semi();

    // The CRTC: 640x480, 8 bits a pixel, from the start of video RAM.
    let crtc = f.colon();
    let (htotal, vtotal) = (800u32, 525u32);
    let words: [(u32, u32); 9] = [
        (reg::CRTC_GEN_CNTL, 0),
        (radeon::DISPLAY_BASE_ADDR, 0),
        (reg::CRTC_H_TOTAL_DISP, (w / 8 - 1) << 16 | (htotal / 8 - 1)),
        (reg::CRTC_V_TOTAL_DISP, (h - 1) << 16 | (vtotal - 1)),
        (reg::CRTC_OFFSET, 0),
        (reg::CRTC_PITCH, w / 8),
        (radeon::SURFACE_CNTL, 0),
        (radeon::CRTC_EXT_CNTL, 1 << 15),
        // CRTC_EN, 8 bits a pixel (CRTC_PIX_WIDTH 2), CRTC_EXT_DISP_EN.
        (reg::CRTC_GEN_CNTL, 1 << 25 | 1 << 24 | 2 << 8),
    ];
    for (r, v) in words {
        f.lit(v).lit(r).t(reg_store);
    }
    // DAC_CNTL: 8 bits a colour component.
    f.lit(reg::DAC_CNTL).t(reg_fetch).lit(1 << 8).t(tok::OR);
    f.lit(reg::DAC_CNTL).t(reg_store);
    f.semi();

    // open, through is-install.
    let open = f.colon();
    f.lit(0x0200_0018).lit(radeon::MMIO_SIZE).t(map).to(regs);
    f.lit(0x4200_0010).lit(16 << 20).t(map).to(fb);
    f.t(crtc).t(load_clut);
    f.t(fb).t(tok::ENCODE_INT).property("address");
    f.t(tok::DEFAULT_FONT).t(tok::SET_FONT);
    f.t(fb).to(tok::FRAME_BUFFER_ADR);
    f.lit(w).lit(h);
    f.lit(w).t(tok::CHAR_WIDTH).t(tok::DIV);
    f.lit(h).t(tok::CHAR_HEIGHT).t(tok::DIV);
    f.t(tok::FB8_INSTALL).semi();
    f.t(tok::B_TICK);
    f.b.extend_from_slice(&open.to_be_bytes());
    f.t(tok::IS_INSTALL);

    f.b.push(tok::END0);
    f.b
}

/// The card's expansion ROM for a monitor whose EDID is `edid`.
pub fn rom(edid: &[u8]) -> Vec<u8> {
    mac_core::pci_rom::build_open_firmware(
        crate::rage128::VENDOR,
        radeon::DEVICE,
        CLASS,
        &fcode(edid),
        ROM_BYTES,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rom_is_an_open_firmware_image_for_the_radeon_7500() {
        let edid = crate::ddc::edid();
        let r = rom(&edid);
        assert_eq!(r.len(), ROM_BYTES);
        let parsed = mac_core::pci_rom::OptionRom::parse(&r).expect("parses");
        let img = parsed.open_firmware().expect("an Open Firmware image");
        assert_eq!((img.vendor, img.device), (0x1002, 0x5157));
        assert_eq!(img.class, CLASS);
    }

    #[test]
    fn the_fcode_names_the_node_and_carries_its_properties() {
        let edid = crate::ddc::edid();
        let f = fcode(&edid);
        let has = |s: &[u8]| f.windows(s.len()).any(|w| w == s);
        for s in [
            &b"ATY,Rage6"[..],
            b"ATY,Rage6ag",
            b"display",
            b"compatible",
            b"AAPL,slot-name",
            b"AGP",
            b"EDID",
            b"set-colors",
            b"color!",
            b"map-in",
            b"linebytes",
            b"AGP_Address_Block",
        ] {
            assert!(has(s), "{}", String::from_utf8_lossy(s));
        }
        assert!(has(&edid[..64]), "the EDID's bytes");
        assert_eq!(*f.last().unwrap(), tok::END0);
        assert!(!fcode(&[]).windows(4).any(|w| w == b"EDID"));
    }

    #[test]
    fn a_loop_s_offsets_count_from_the_offset_itself() {
        let mut f = Fcode::new();
        let at = f.begin_qdo();
        f.t(tok::DUP);
        f.end_loop(at);
        // b(?do) off off dup b(loop) off off
        assert_eq!(f.b, [0x18, 0x00, 0x06, 0x47, 0x15, 0xFF, 0xFE]);
    }

    #[test]
    fn the_palette_is_the_mac_os_s_standard_one() {
        let c = mac_clut();
        assert_eq!(c[0], [0xFF; 3]);
        assert_eq!(c[214], [0, 0, 0x33]);
        assert_eq!(c[255], [0; 3]);
        assert_eq!(c[1], [0xFF, 0xFF, 0xCC]);
        assert_eq!(c[215], [0xEE, 0, 0]);
        assert_eq!(c[254], [0x11; 3]);
    }
}
