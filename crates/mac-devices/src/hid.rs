//! Virtual low-speed USB 1.1 HID devices: a boot-protocol keyboard and a
//! boot-protocol mouse, each a single configuration with one HID interface
//! (class 3, subclass 1 boot, protocol 1 keyboard / 2 mouse) and an
//! interrupt IN endpoint 1 polled every 10 ms.
//!
//! The default control pipe follows USB 1.1 chapter 9: a SETUP packet, an
//! optional data stage in packets of [`EP0_MAX`] bytes, and a status stage
//! in the other direction. Supported requests: GET_STATUS, CLEAR_FEATURE,
//! SET_FEATURE (accepted), SET_ADDRESS (taken after the status stage),
//! GET_DESCRIPTOR (device, configuration, string, HID, report),
//! GET/SET_CONFIGURATION, GET/SET_INTERFACE, and the HID class requests
//! GET_REPORT, GET_IDLE, GET_PROTOCOL, SET_REPORT (the keyboard's LEDs),
//! SET_IDLE, SET_PROTOCOL. Anything else stalls.
//!
//! The keyboard sends an 8-byte report (modifiers, reserved, six key
//! usages) whenever its state changes; the mouse a 3-byte report (buttons,
//! dx, dy) while it has movement or a button change to report. Reports are
//! queued, one per interrupt transfer, so typed text arrives as a press and
//! a release per key in order.

use std::collections::VecDeque;

/// The default pipe's packet size (a low-speed device: 8).
pub const EP0_MAX: usize = 8;
/// The interrupt endpoint's polling interval in milliseconds.
pub const POLL_MS: u8 = 10;
/// Vendor ID of the virtual devices (pid.codes, the open-source vendor
/// ID; the product IDs below are this emulator's own).
pub const VENDOR: u16 = 0x1209;

/// What a device answered for one packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Handshake {
    /// Data (for IN) or an acknowledgement (for OUT/SETUP, empty).
    Ack(Vec<u8>),
    /// Nothing to send yet; ask again later.
    Nak,
    /// The request or endpoint is not supported.
    Stall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Keyboard,
    Mouse,
}

/// A control transfer in progress on endpoint 0.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Control {
    setup: [u8; 8],
    /// Device-to-host: the data still to send.
    data_in: Vec<u8>,
    pos: usize,
    /// Host-to-device: the data received.
    data_out: Vec<u8>,
    /// The request is unsupported: the data and status stages stall.
    stall: bool,
}

impl Control {
    fn device_to_host(&self) -> bool {
        self.setup[0] & 0x80 != 0
    }
    fn length(&self) -> usize {
        usize::from(u16::from_le_bytes([self.setup[6], self.setup[7]]))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct HidDevice {
    pub kind: Kind,
    /// The USB address (0 until SET_ADDRESS).
    pub address: u8,
    pending_address: Option<u8>,
    /// The configuration value (0 = not configured).
    pub configuration: u8,
    /// 0 = boot protocol, 1 = report protocol.
    pub protocol: u8,
    /// SET_IDLE's duration (in 4 ms units; 0 = report only on change).
    pub idle: u8,
    /// The keyboard's LED byte from SET_REPORT (Num, Caps, Scroll...).
    pub leds: u8,
    control: Option<Control>,
    /// Reports waiting for the interrupt endpoint.
    pub reports: VecDeque<Vec<u8>>,
    /// Keyboard state: the modifier byte and the keys down (usages).
    modifiers: u8,
    keys: Vec<u8>,
    /// Mouse state: buttons and movement not reported yet.
    buttons: u8,
    dx: i32,
    dy: i32,
    /// Wheel clicks not reported yet (up positive). Not in a save state,
    /// which keeps the states saved before it loadable.
    #[serde(skip)]
    wheel: i32,
    /// The last report sent (GET_REPORT answers it).
    last: Vec<u8>,
    /// Requests seen (bmRequestType, bRequest, wValue), for diagnostics.
    pub requests: Vec<(u8, u8, u16)>,
    /// Interrupt reports delivered.
    pub delivered: u64,
}

impl HidDevice {
    pub fn keyboard() -> HidDevice {
        HidDevice::new(Kind::Keyboard)
    }

    pub fn mouse() -> HidDevice {
        HidDevice::new(Kind::Mouse)
    }

    fn new(kind: Kind) -> HidDevice {
        HidDevice {
            kind,
            address: 0,
            pending_address: None,
            configuration: 0,
            protocol: 1,
            idle: 0,
            leds: 0,
            control: None,
            reports: VecDeque::new(),
            modifiers: 0,
            keys: Vec::new(),
            buttons: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            last: match kind {
                Kind::Keyboard => vec![0; 8],
                Kind::Mouse => vec![0; 3],
            },
            requests: Vec::new(),
            delivered: 0,
        }
    }

    /// A bus reset on the device's port: address 0, unconfigured. Input
    /// waiting is kept, and a keyboard with keys down reports them again
    /// (Open Firmware and the Mac OS each reset the bus and then look for
    /// keys held since power-on, such as Command-Option-O-F).
    pub fn reset(&mut self) {
        self.address = 0;
        self.pending_address = None;
        self.configuration = 0;
        self.protocol = 1;
        self.idle = 0;
        self.control = None;
        if self.kind == Kind::Keyboard && (self.modifiers != 0 || !self.keys.is_empty()) {
            self.reports.clear();
            self.queue_keyboard();
        }
    }

    /// Low speed (1.5 Mbit/s), as boot keyboards and mice are.
    pub fn low_speed(&self) -> bool {
        true
    }

    /// The interrupt endpoint's packet size.
    pub fn interrupt_max(&self) -> usize {
        match self.kind {
            Kind::Keyboard => 8,
            Kind::Mouse => 4,
        }
    }

    pub fn device_descriptor(&self) -> Vec<u8> {
        let product: u16 = match self.kind {
            Kind::Keyboard => 0x7701,
            Kind::Mouse => 0x7702,
        };
        let v = VENDOR.to_le_bytes();
        let p = product.to_le_bytes();
        vec![
            18,
            1,
            0x10,
            0x01, // USB 1.1
            0,
            0,
            0, // class in the interface
            EP0_MAX as u8,
            v[0],
            v[1],
            p[0],
            p[1],
            0x00,
            0x01, // device 1.00
            1,
            2,
            0, // manufacturer, product, no serial number
            1, // one configuration
        ]
    }

    pub fn report_descriptor(&self) -> &'static [u8] {
        match self.kind {
            Kind::Keyboard => KEYBOARD_REPORT,
            Kind::Mouse => MOUSE_REPORT,
        }
    }

    fn hid_descriptor(&self) -> Vec<u8> {
        let n = (self.report_descriptor().len() as u16).to_le_bytes();
        vec![9, 0x21, 0x10, 0x01, 0, 1, 0x22, n[0], n[1]]
    }

    pub fn configuration_descriptor(&self) -> Vec<u8> {
        let protocol = match self.kind {
            Kind::Keyboard => 1,
            Kind::Mouse => 2,
        };
        let mut d = vec![
            9, 2, 0, 0, // total length below
            1, 1, 0,    // one interface, configuration value 1, no string
            0xA0, // bus powered, remote wake-up
            50,   // 100 mA
            // Interface 0: HID, boot subclass.
            9, 4, 0, 0, 1, 3, 1, protocol, 0,
        ];
        d.extend(self.hid_descriptor());
        // Endpoint 1 IN, interrupt.
        d.extend([7, 5, 0x81, 3, self.interrupt_max() as u8, 0, POLL_MS]);
        let total = (d.len() as u16).to_le_bytes();
        d[2] = total[0];
        d[3] = total[1];
        d
    }

    fn string_descriptor(&self, index: u8) -> Option<Vec<u8>> {
        let text = match index {
            0 => return Some(vec![4, 3, 0x09, 0x04]), // US English
            1 => "mac_classic emulator",
            2 => match self.kind {
                Kind::Keyboard => "Emulated USB Keyboard",
                Kind::Mouse => "Emulated USB Mouse",
            },
            _ => return None,
        };
        let mut d = vec![0, 3];
        for u in text.encode_utf16() {
            d.extend(u.to_le_bytes());
        }
        d[0] = d.len() as u8;
        Some(d)
    }

    /// A SETUP packet to endpoint 0 (always acknowledged; an unsupported
    /// request stalls in its data or status stage).
    pub fn setup(&mut self, packet: &[u8]) -> Handshake {
        let mut setup = [0u8; 8];
        let n = packet.len().min(8);
        setup[..n].copy_from_slice(&packet[..n]);
        let mut c = Control {
            setup,
            ..Control::default()
        };
        let value = u16::from_le_bytes([setup[2], setup[3]]);
        self.requests.push((setup[0], setup[1], value));
        if c.device_to_host() {
            match self.answer(&setup) {
                Some(mut d) => {
                    d.truncate(c.length());
                    c.data_in = d;
                }
                None => c.stall = true,
            }
        } else {
            c.stall = !self.accepts(&setup);
        }
        self.control = Some(c);
        Handshake::Ack(Vec::new())
    }

    /// The data a device-to-host request returns (None: stall).
    fn answer(&self, s: &[u8; 8]) -> Option<Vec<u8>> {
        let (rt, req) = (s[0], s[1]);
        let value = u16::from_le_bytes([s[2], s[3]]);
        let (dtype, index) = ((value >> 8) as u8, value as u8);
        match (rt & 0x60, req) {
            // Standard requests.
            // GET_STATUS: not self-powered, no remote wake-up, no halt.
            (0x00, 0) => Some(vec![0, 0]),
            (0x00, 6) => match dtype {
                1 => Some(self.device_descriptor()),
                2 => Some(self.configuration_descriptor()),
                3 => self.string_descriptor(index),
                0x21 => Some(self.hid_descriptor()),
                0x22 => Some(self.report_descriptor().to_vec()),
                _ => None,
            },
            (0x00, 8) => Some(vec![self.configuration]),
            (0x00, 10) => Some(vec![0]),
            // HID class requests.
            (0x20, 1) => Some(self.last.clone()),
            (0x20, 2) => Some(vec![self.idle]),
            (0x20, 3) => Some(vec![self.protocol]),
            _ => None,
        }
    }

    /// Whether a host-to-device request is supported.
    fn accepts(&self, s: &[u8; 8]) -> bool {
        matches!(
            (s[0] & 0x60, s[1]),
            (0x00, 1) | (0x00, 3) | (0x00, 5) | (0x00, 9) | (0x00, 11) | (0x20, 9..=11)
        )
    }

    /// Carry out a host-to-device request at its status stage.
    fn execute(&mut self, c: &Control) {
        let s = &c.setup;
        let value = u16::from_le_bytes([s[2], s[3]]);
        match (s[0] & 0x60, s[1]) {
            (0x00, 5) => self.pending_address = Some((value & 0x7F) as u8),
            (0x00, 9) => self.configuration = value as u8,
            (0x20, 9) => {
                if self.kind == Kind::Keyboard {
                    if let Some(&b) = c.data_out.first() {
                        self.leds = b;
                    }
                }
            }
            (0x20, 10) => self.idle = (value >> 8) as u8,
            (0x20, 11) => self.protocol = (value & 1) as u8,
            _ => {}
        }
    }

    /// An IN token to endpoint `ep`, at most `max` bytes.
    pub fn data_in(&mut self, ep: u8, max: usize) -> Handshake {
        if ep == 0 {
            let Some(c) = self.control.as_mut() else {
                return Handshake::Stall;
            };
            if c.stall {
                return Handshake::Stall;
            }
            if c.device_to_host() {
                // The data stage.
                let n = (c.data_in.len() - c.pos).min(max).min(EP0_MAX);
                let d = c.data_in[c.pos..c.pos + n].to_vec();
                c.pos += n;
                return Handshake::Ack(d);
            }
            // The status stage of a host-to-device request.
            let c = self.control.take().expect("checked");
            self.execute(&c);
            if let Some(a) = self.pending_address.take() {
                self.address = a;
            }
            return Handshake::Ack(Vec::new());
        }
        if ep != 1 || self.configuration == 0 {
            return Handshake::Stall;
        }
        if self.kind == Kind::Mouse && self.reports.is_empty() {
            self.mouse_report();
        }
        match self.reports.pop_front() {
            Some(mut r) => {
                r.truncate(max);
                self.last = r.clone();
                self.delivered += 1;
                Handshake::Ack(r)
            }
            None => Handshake::Nak,
        }
    }

    /// An OUT (or the status stage's zero-length) packet to `ep`.
    pub fn data_out(&mut self, ep: u8, data: &[u8]) -> Handshake {
        if ep != 0 {
            return Handshake::Stall;
        }
        let Some(c) = self.control.as_mut() else {
            return Handshake::Stall;
        };
        if c.stall {
            return Handshake::Stall;
        }
        if c.device_to_host() {
            // The status stage after the data.
            self.control = None;
        } else {
            c.data_out.extend_from_slice(data);
        }
        Handshake::Ack(Vec::new())
    }

    // --- Input from the host. ---

    /// Press or release a key (a HID keyboard usage, page 7). Modifier
    /// usages `0xE0`-`0xE7` go to the modifier byte.
    pub fn key(&mut self, usage: u8, down: bool) {
        if self.kind != Kind::Keyboard {
            return;
        }
        if (0xE0..=0xE7).contains(&usage) {
            let bit = 1 << (usage - 0xE0);
            if down {
                self.modifiers |= bit;
            } else {
                self.modifiers &= !bit;
            }
        } else if down {
            if !self.keys.contains(&usage) {
                self.keys.push(usage);
            }
        } else {
            self.keys.retain(|k| *k != usage);
        }
        self.queue_keyboard();
    }

    fn queue_keyboard(&mut self) {
        let mut r = vec![self.modifiers, 0, 0, 0, 0, 0, 0, 0];
        if self.keys.len() > 6 {
            // Phantom state: too many keys.
            r[2..].fill(1);
        } else {
            for (i, k) in self.keys.iter().enumerate() {
                r[2 + i] = *k;
            }
        }
        self.reports.push_back(r);
    }

    /// Type `text` (US layout): a press and a release report per
    /// character, with Shift where the character needs it. Characters
    /// without a key are skipped.
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            if let Some((usage, shift)) = hid_usage(ch) {
                if shift {
                    self.key(LEFT_SHIFT, true);
                }
                self.key(usage, true);
                self.key(usage, false);
                if shift {
                    self.key(LEFT_SHIFT, false);
                }
            }
        }
    }

    /// Move the mouse by (dx, dy) and set its buttons (bit 0 left, 1
    /// right, 2 middle).
    pub fn move_mouse(&mut self, dx: i32, dy: i32, buttons: u8) {
        if self.kind != Kind::Mouse {
            return;
        }
        if buttons != self.buttons {
            // Report the movement so far with the old buttons first, then
            // the button change, so a click lands where it was aimed.
            self.mouse_report();
            self.buttons = buttons;
            let r = self.report(0, 0, 0);
            self.reports.push_back(r);
        }
        self.dx += dx;
        self.dy += dy;
    }

    /// Turn the wheel by `clicks` (up positive). Only in the report
    /// protocol: a host that set the boot protocol takes three bytes.
    pub fn turn_wheel(&mut self, clicks: i32) {
        if self.kind == Kind::Mouse && self.protocol == 1 {
            self.wheel += clicks;
        }
    }

    /// A mouse report: buttons, x, y, and in the report protocol the
    /// wheel (the report descriptor's fourth byte).
    fn report(&self, x: i32, y: i32, wheel: i32) -> Vec<u8> {
        let mut r = vec![self.buttons, x as i8 as u8, y as i8 as u8];
        if self.protocol == 1 {
            r.push(wheel as i8 as u8);
        }
        r
    }

    /// The buttons held now (bit 0 left).
    pub fn buttons(&self) -> u8 {
        self.buttons
    }

    /// Queue a report of the movement not reported yet (at most 127 a
    /// report each way).
    fn mouse_report(&mut self) {
        while self.dx != 0 || self.dy != 0 || self.wheel != 0 {
            let x = self.dx.clamp(-127, 127);
            let y = self.dy.clamp(-127, 127);
            let w = self.wheel.clamp(-127, 127);
            self.dx -= x;
            self.dy -= y;
            self.wheel -= w;
            let r = self.report(x, y, w);
            self.reports.push_back(r);
        }
    }
}

/// Left Shift's usage.
pub const LEFT_SHIFT: u8 = 0xE1;
/// Left GUI (the Command key on a Mac).
pub const LEFT_GUI: u8 = 0xE3;
/// Left Alt (Option).
pub const LEFT_ALT: u8 = 0xE2;

/// The HID keyboard usage of an ADB key code (Apple Extended Keyboard, US
/// layout), so the desktop's ADB key codes drive the USB keyboard.
pub fn adb_to_hid(code: u8) -> Option<u8> {
    // Index = ADB code; 0 = no key.
    const MAP: [u8; 0x80] = [
        0x04, 0x16, 0x07, 0x09, 0x0B, 0x0A, 0x1D, 0x1B, // a s d f h g z x
        0x06, 0x19, 0x64, 0x05, 0x14, 0x1A, 0x08, 0x15, // c v (iso) b q w e r
        0x1C, 0x17, 0x1E, 0x1F, 0x20, 0x21, 0x23, 0x22, // y t 1 2 3 4 6 5
        0x2E, 0x26, 0x24, 0x2D, 0x25, 0x27, 0x30, 0x12, // = 9 7 - 8 0 ] o
        0x18, 0x2F, 0x0C, 0x13, 0x28, 0x0F, 0x0D, 0x34, // u [ i p Return l j '
        0x0E, 0x33, 0x31, 0x36, 0x38, 0x11, 0x10, 0x37, // k ; \ , / n m .
        0x2B, 0x2C, 0x35, 0x2A, 0x58, 0x29, 0xE0,
        0xE3, // Tab Space ` Delete Enter Esc Ctrl Cmd
        0xE1, 0x39, 0xE2, 0x50, 0x4F, 0x51, 0x52,
        0x00, // Shift Caps Option Left Right Down Up
        0x00, 0x63, 0x00, 0x55, 0x00, 0x57, 0x00, 0x53, // . * + Clear
        0x00, 0x00, 0x00, 0x54, 0x58, 0x00, 0x56, 0x00, // / Enter -
        0x00, 0x67, 0x62, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, // = 0 1 2 3 4 5
        0x5E, 0x5F, 0x00, 0x60, 0x61, 0x00, 0x00, 0x00, // 6 7 8 9
        0x3E, 0x3F, 0x40, 0x3C, 0x41, 0x42, 0x00, 0x44, // F5 F6 F7 F3 F8 F9 . F11
        0x00, 0x68, 0x00, 0x69, 0x00, 0x43, 0x00, 0x45, // F13 F14 F10 F12
        0x00, 0x6A, 0x49, 0x4A, 0x4B, 0x4C, 0x3D, 0x4D, // F15 Help Home PgUp Del F4 End
        0x3B, 0x4E, 0x3A, 0xE5, 0xE6, 0xE4, 0x00,
        0x66, // F2 PgDn F1 RShift ROption RCtrl . Power
    ];
    MAP.get(usize::from(code)).copied().filter(|u| *u != 0)
}

/// The HID keyboard usage of a character on a US keyboard, and whether it
/// needs Shift.
pub fn hid_usage(ch: char) -> Option<(u8, bool)> {
    let c = match ch {
        '\n' | '\r' => return Some((0x28, false)),
        '\t' => return Some((0x2B, false)),
        '\x08' => return Some((0x2A, false)),
        '\x1B' => return Some((0x29, false)),
        ' ' => return Some((0x2C, false)),
        c if c.is_ascii() => c as u8,
        _ => return None,
    };
    if c.is_ascii_lowercase() {
        return Some((0x04 + c - b'a', false));
    }
    if c.is_ascii_uppercase() {
        return Some((0x04 + c - b'A', true));
    }
    if (b'1'..=b'9').contains(&c) {
        return Some((0x1E + c - b'1', false));
    }
    if c == b'0' {
        return Some((0x27, false));
    }
    const PLAIN: &[(u8, u8)] = &[
        (b'-', 0x2D),
        (b'=', 0x2E),
        (b'[', 0x2F),
        (b']', 0x30),
        (b'\\', 0x31),
        (b';', 0x33),
        (b'\'', 0x34),
        (b'`', 0x35),
        (b',', 0x36),
        (b'.', 0x37),
        (b'/', 0x38),
    ];
    const SHIFTED: &[(u8, u8)] = &[
        (b'!', 0x1E),
        (b'@', 0x1F),
        (b'#', 0x20),
        (b'$', 0x21),
        (b'%', 0x22),
        (b'^', 0x23),
        (b'&', 0x24),
        (b'*', 0x25),
        (b'(', 0x26),
        (b')', 0x27),
        (b'_', 0x2D),
        (b'+', 0x2E),
        (b'{', 0x2F),
        (b'}', 0x30),
        (b'|', 0x31),
        (b':', 0x33),
        (b'"', 0x34),
        (b'~', 0x35),
        (b'<', 0x36),
        (b'>', 0x37),
        (b'?', 0x38),
    ];
    if let Some(&(_, u)) = PLAIN.iter().find(|(k, _)| *k == c) {
        return Some((u, false));
    }
    SHIFTED
        .iter()
        .find(|(k, _)| *k == c)
        .map(|&(_, u)| (u, true))
}

/// The boot keyboard's report descriptor (HID 1.11, appendix B.1):
/// modifiers, a reserved byte, five LEDs out, six key usages.
pub const KEYBOARD_REPORT: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x06, // Usage (Keyboard)
    0xA1, 0x01, // Collection (Application)
    0x05, 0x07, //   Usage Page (Key Codes)
    0x19, 0xE0, //   Usage Minimum (224)
    0x29, 0xE7, //   Usage Maximum (231)
    0x15, 0x00, //   Logical Minimum (0)
    0x25, 0x01, //   Logical Maximum (1)
    0x75, 0x01, //   Report Size (1)
    0x95, 0x08, //   Report Count (8)
    0x81, 0x02, //   Input (Data, Variable, Absolute): modifiers
    0x95, 0x01, //   Report Count (1)
    0x75, 0x08, //   Report Size (8)
    0x81, 0x01, //   Input (Constant): reserved
    0x95, 0x05, //   Report Count (5)
    0x75, 0x01, //   Report Size (1)
    0x05, 0x08, //   Usage Page (LEDs)
    0x19, 0x01, //   Usage Minimum (1)
    0x29, 0x05, //   Usage Maximum (5)
    0x91, 0x02, //   Output (Data, Variable, Absolute): LEDs
    0x95, 0x01, //   Report Count (1)
    0x75, 0x03, //   Report Size (3)
    0x91, 0x01, //   Output (Constant): padding
    0x95, 0x06, //   Report Count (6)
    0x75, 0x08, //   Report Size (8)
    0x15, 0x00, //   Logical Minimum (0)
    0x25, 0x65, //   Logical Maximum (101)
    0x05, 0x07, //   Usage Page (Key Codes)
    0x19, 0x00, //   Usage Minimum (0)
    0x29, 0x65, //   Usage Maximum (101)
    0x81, 0x00, //   Input (Data, Array): keys
    0xC0, // End Collection
];

/// The boot mouse's report descriptor (HID 1.11, appendix B.2): three
/// buttons and relative X and Y, and a wheel after them. A host using the
/// boot protocol reads the first three bytes only (and gets only those).
pub const MOUSE_REPORT: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x02, // Usage (Mouse)
    0xA1, 0x01, // Collection (Application)
    0x09, 0x01, //   Usage (Pointer)
    0xA1, 0x00, //   Collection (Physical)
    0x05, 0x09, //     Usage Page (Buttons)
    0x19, 0x01, //     Usage Minimum (1)
    0x29, 0x03, //     Usage Maximum (3)
    0x15, 0x00, //     Logical Minimum (0)
    0x25, 0x01, //     Logical Maximum (1)
    0x95, 0x03, //     Report Count (3)
    0x75, 0x01, //     Report Size (1)
    0x81, 0x02, //     Input (Data, Variable, Absolute): buttons
    0x95, 0x01, //     Report Count (1)
    0x75, 0x05, //     Report Size (5)
    0x81, 0x01, //     Input (Constant): padding
    0x05, 0x01, //     Usage Page (Generic Desktop)
    0x09, 0x30, //     Usage (X)
    0x09, 0x31, //     Usage (Y)
    0x09, 0x38, //     Usage (Wheel)
    0x15, 0x81, //     Logical Minimum (-127)
    0x25, 0x7F, //     Logical Maximum (127)
    0x75, 0x08, //     Report Size (8)
    0x95, 0x03, //     Report Count (3)
    0x81, 0x06, //     Input (Data, Variable, Relative): X, Y, wheel
    0xC0, //   End Collection
    0xC0, // End Collection
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A whole control read through the pipe: SETUP, IN packets, OUT status.
    fn control_read(d: &mut HidDevice, setup: [u8; 8]) -> Option<Vec<u8>> {
        assert_eq!(d.setup(&setup), Handshake::Ack(vec![]));
        let mut out = Vec::new();
        loop {
            match d.data_in(0, EP0_MAX) {
                Handshake::Ack(p) => {
                    let n = p.len();
                    out.extend(p);
                    if n < EP0_MAX {
                        break;
                    }
                }
                Handshake::Stall => return None,
                Handshake::Nak => panic!("NAK on the control pipe"),
            }
        }
        assert_eq!(d.data_out(0, &[]), Handshake::Ack(vec![]));
        Some(out)
    }

    fn control_write(d: &mut HidDevice, setup: [u8; 8], data: &[u8]) -> bool {
        d.setup(&setup);
        if !data.is_empty() && d.data_out(0, data) == Handshake::Stall {
            return false;
        }
        d.data_in(0, EP0_MAX) == Handshake::Ack(vec![])
    }

    #[test]
    fn the_keyboard_describes_itself_as_a_boot_keyboard() {
        let mut k = HidDevice::keyboard();
        let dev = control_read(&mut k, [0x80, 6, 0, 1, 0, 0, 18, 0]).unwrap();
        assert_eq!(dev.len(), 18);
        assert_eq!(&dev[..2], &[18, 1]);
        assert_eq!(dev[7], 8, "bMaxPacketSize0");
        assert_eq!(u16::from_le_bytes([dev[8], dev[9]]), VENDOR);
        // A short first read (8 bytes) as hosts do before SET_ADDRESS.
        assert_eq!(
            control_read(&mut k, [0x80, 6, 0, 1, 0, 0, 8, 0]).unwrap(),
            dev[..8]
        );
        let cfg = control_read(&mut k, [0x80, 6, 0, 2, 0, 0, 0xFF, 0]).unwrap();
        assert_eq!(cfg.len(), 34);
        assert_eq!(u16::from_le_bytes([cfg[2], cfg[3]]), 34);
        // Interface: HID, boot, keyboard.
        assert_eq!(&cfg[9..18], &[9, 4, 0, 0, 1, 3, 1, 1, 0]);
        // HID descriptor naming the report descriptor's length.
        assert_eq!(cfg[19], 0x21);
        assert_eq!(usize::from(cfg[25]), KEYBOARD_REPORT.len());
        // Endpoint 1 IN, interrupt, 8 bytes, 10 ms.
        assert_eq!(&cfg[27..34], &[7, 5, 0x81, 3, 8, 0, 10]);
        let rep = control_read(&mut k, [0x81, 6, 0, 0x22, 0, 0, 0x80, 0]).unwrap();
        assert_eq!(rep, KEYBOARD_REPORT);
        let s = control_read(&mut k, [0x80, 6, 2, 3, 9, 4, 0xFF, 0]).unwrap();
        assert_eq!(usize::from(s[0]), s.len());
        assert_eq!(s[2], b'E');
        // Unknown descriptor type: stall.
        assert_eq!(control_read(&mut k, [0x80, 6, 0, 7, 0, 0, 8, 0]), None);
    }

    #[test]
    fn the_mouse_describes_itself_as_a_boot_mouse() {
        let mut m = HidDevice::mouse();
        let cfg = control_read(&mut m, [0x80, 6, 0, 2, 0, 0, 0xFF, 0]).unwrap();
        assert_eq!(&cfg[9..18], &[9, 4, 0, 0, 1, 3, 1, 2, 0]);
        assert_eq!(&cfg[27..34], &[7, 5, 0x81, 3, 4, 0, 10]);
        let rep = control_read(&mut m, [0x81, 6, 0, 0x22, 0, 0, 0xFF, 0]).unwrap();
        assert_eq!(rep, MOUSE_REPORT);
    }

    /// The wheel is the report's fourth byte in the report protocol; in
    /// the boot protocol reports are three bytes and the wheel is left out.
    #[test]
    fn the_mouse_reports_its_wheel_in_the_report_protocol_only() {
        let mut m = HidDevice::mouse();
        m.configuration = 1;
        m.turn_wheel(2);
        m.move_mouse(5, -3, 0);
        assert_eq!(m.data_in(1, 8), Handshake::Ack(vec![0, 5, 0xFD, 2]));
        m.turn_wheel(-1);
        assert_eq!(m.data_in(1, 8), Handshake::Ack(vec![0, 0, 0, 0xFF]));
        m.move_mouse(0, 0, 1);
        assert_eq!(m.data_in(1, 8), Handshake::Ack(vec![1, 0, 0, 0]));
        // SET_PROTOCOL 0: the boot protocol.
        assert!(control_write(&mut m, [0x21, 11, 0, 0, 0, 0, 0, 0], &[]));
        m.turn_wheel(3);
        m.move_mouse(1, 1, 1);
        assert_eq!(m.data_in(1, 8), Handshake::Ack(vec![1, 1, 1]));
        assert_eq!(m.data_in(1, 8), Handshake::Nak);
    }

    #[test]
    fn address_and_configuration_take_effect_after_the_status_stage() {
        let mut k = HidDevice::keyboard();
        k.setup(&[0x00, 5, 7, 0, 0, 0, 0, 0]);
        assert_eq!(k.address, 0);
        assert_eq!(k.data_in(0, 8), Handshake::Ack(vec![]));
        assert_eq!(k.address, 7);
        // Not configured: the interrupt endpoint stalls.
        assert_eq!(k.data_in(1, 8), Handshake::Stall);
        assert!(control_write(&mut k, [0x00, 9, 1, 0, 0, 0, 0, 0], &[]));
        assert_eq!(k.configuration, 1);
        assert_eq!(
            control_read(&mut k, [0x80, 8, 0, 0, 0, 0, 1, 0]).unwrap(),
            vec![1]
        );
        // HID class requests.
        assert!(control_write(&mut k, [0x21, 11, 0, 0, 0, 0, 0, 0], &[]));
        assert_eq!(k.protocol, 0, "boot protocol");
        assert!(control_write(&mut k, [0x21, 10, 0, 0, 0, 0, 0, 0], &[]));
        assert!(control_write(&mut k, [0x21, 9, 0, 2, 0, 0, 1, 0], &[0x02]));
        assert_eq!(k.leds, 2, "Caps Lock LED");
        assert_eq!(
            control_read(&mut k, [0xA1, 3, 0, 0, 0, 0, 1, 0]).unwrap(),
            vec![0]
        );
        // An unknown request stalls in its status stage.
        assert!(!control_write(&mut k, [0x40, 0x55, 0, 0, 0, 0, 0, 0], &[]));
        // A bus reset forgets the address and configuration.
        k.reset();
        assert_eq!((k.address, k.configuration), (0, 0));
    }

    #[test]
    fn keys_and_text_arrive_as_boot_reports() {
        let mut k = HidDevice::keyboard();
        k.configuration = 1;
        assert_eq!(k.data_in(1, 8), Handshake::Nak, "nothing to say");
        k.type_text("aB");
        let mut got = Vec::new();
        while let Handshake::Ack(r) = k.data_in(1, 8) {
            got.push(r);
        }
        assert_eq!(
            got,
            vec![
                vec![0, 0, 4, 0, 0, 0, 0, 0],
                vec![0, 0, 0, 0, 0, 0, 0, 0],
                vec![2, 0, 0, 0, 0, 0, 0, 0],
                vec![2, 0, 5, 0, 0, 0, 0, 0],
                vec![2, 0, 0, 0, 0, 0, 0, 0],
                vec![0, 0, 0, 0, 0, 0, 0, 0],
            ]
        );
        assert_eq!(hid_usage('\r'), Some((0x28, false)));
        assert_eq!(hid_usage('0'), Some((0x27, false)));
        assert_eq!(hid_usage('?'), Some((0x38, true)));
        assert_eq!(hid_usage('-'), Some((0x2D, false)));
    }

    #[test]
    fn mouse_motion_is_split_into_reports_and_clicks_keep_their_place() {
        let mut m = HidDevice::mouse();
        m.configuration = 1;
        assert_eq!(m.data_in(1, 4), Handshake::Nak);
        m.move_mouse(200, -10, 0);
        m.move_mouse(0, 0, 1);
        let mut got = Vec::new();
        while let Handshake::Ack(r) = m.data_in(1, 4) {
            got.push(r);
        }
        assert_eq!(
            got,
            vec![vec![0, 127, 0xF6, 0], vec![0, 73, 0, 0], vec![1, 0, 0, 0]]
        );
    }
}
