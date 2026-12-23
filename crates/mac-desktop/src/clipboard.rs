//! Text between the host's clipboard and the Mac (F12 > Capture & States,
//! F6 and F7).
//!
//! **Host to Mac** types the text on the Mac's keyboard, one key every two
//! frames, wherever the Mac's insertion point is: no software is needed in
//! the Mac, and it works in every system. What a US keyboard cannot type
//! without the Option key is replaced by something close or left out.
//!
//! **Mac to host** reads the Mac's desk scrap from its memory: the Scrap
//! Manager's globals `ScrapSize` (`$960`), `ScrapHandle` (`$964`) and
//! `ScrapState` (`$96A`), then the `TEXT` item among the scrap's items
//! (type, length, data padded to an even length). The text is MacRoman
//! with carriage returns. When the desk scrap has no text, TextEdit's own
//! scrap (`TEScrpLength` `$AB0`, `TEScrpHandle` `$AB4`) is used: programs
//! may keep a copy there until they are switched out.

use std::collections::VecDeque;

const SCRAP_SIZE: u32 = 0x960;
const SCRAP_HANDLE: u32 = 0x964;
const SCRAP_STATE: u32 = 0x96A;
const TE_SCRAP_LENGTH: u32 = 0xAB0;
const TE_SCRAP_HANDLE: u32 = 0xAB4;
/// More than this is not a clipboard anyone meant to carry over.
const SCRAP_LIMIT: u32 = 4 << 20;

/// The most characters one paste types (about five and a half minutes).
pub const PASTE_LIMIT: usize = 10_000;

const SHIFT: u8 = 0x38;
const RETURN: u8 = 0x24;
const TAB: u8 = 0x30;

/// Why the Mac's clipboard gave no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapError {
    Empty,
    /// The scrap is in the Clipboard file, not in memory.
    OnDisk,
    NoText,
    /// The handle or its contents are not in memory that can be read.
    Unreadable,
}

impl ScrapError {
    pub fn text(self) -> &'static str {
        match self {
            ScrapError::Empty => "The Mac's clipboard is empty",
            ScrapError::OnDisk => "The Mac keeps its clipboard on disk just now, not in memory",
            ScrapError::NoText => "The Mac's clipboard holds no text",
            ScrapError::Unreadable => "The Mac's clipboard could not be read",
        }
    }
}

/// Reads of the Mac's memory as the Mac OS addresses it.
struct Memory<'a> {
    /// The byte at a logical address, `None` where there is no memory.
    read: &'a mut dyn FnMut(u32) -> Option<u8>,
    /// The address bits that count (24 of them in 24-bit mode, where the
    /// top byte of a master pointer holds flags).
    mask: u32,
}

impl Memory<'_> {
    fn byte(&mut self, addr: u32) -> Option<u8> {
        (self.read)(addr & self.mask)
    }

    fn word(&mut self, addr: u32) -> Option<u16> {
        Some(u16::from(self.byte(addr)?) << 8 | u16::from(self.byte(addr.wrapping_add(1))?))
    }

    fn long(&mut self, addr: u32) -> Option<u32> {
        Some(u32::from(self.word(addr)?) << 16 | u32::from(self.word(addr.wrapping_add(2))?))
    }

    fn bytes(&mut self, addr: u32, len: u32) -> Option<Vec<u8>> {
        (0..len).map(|k| self.byte(addr.wrapping_add(k))).collect()
    }

    /// Where a handle's block is.
    fn deref(&mut self, handle: u32) -> Option<u32> {
        match handle & self.mask {
            0 => None,
            h => Some(self.long(h)? & self.mask).filter(|&p| p != 0),
        }
    }
}

/// The text on the Mac's clipboard, as the host writes it (line feeds).
/// `read` gives the byte at a logical address of the Mac (`None` where
/// there is no memory) and `mask` the address bits that count.
pub fn scrap_text(
    read: &mut dyn FnMut(u32) -> Option<u8>,
    mask: u32,
) -> Result<String, ScrapError> {
    let mut m = Memory { read, mask };
    let found = match desk_scrap(&mut m) {
        Ok(t) => Ok(t),
        // TextEdit's scrap stands in when the desk scrap has no text.
        Err(e) => te_scrap(&mut m).ok_or(e),
    }?;
    Ok(mac_core::hfs_read::mac_roman(&found).replace('\r', "\n"))
}

fn desk_scrap(m: &mut Memory) -> Result<Vec<u8>, ScrapError> {
    let size = m.long(SCRAP_SIZE).ok_or(ScrapError::Unreadable)?;
    let state = m.word(SCRAP_STATE).ok_or(ScrapError::Unreadable)? as i16;
    if size == 0 {
        return Err(ScrapError::Empty);
    }
    if size > SCRAP_LIMIT {
        return Err(ScrapError::Unreadable);
    }
    let handle = m.long(SCRAP_HANDLE).ok_or(ScrapError::Unreadable)?;
    if state <= 0 || handle & m.mask == 0 {
        return Err(ScrapError::OnDisk);
    }
    let base = m.deref(handle).ok_or(ScrapError::Unreadable)?;
    let mut at = 0;
    while at + 8 <= size {
        let kind = m.long(base + at).ok_or(ScrapError::Unreadable)?;
        let len = m.long(base + at + 4).ok_or(ScrapError::Unreadable)?;
        if len > size - at - 8 {
            return Err(ScrapError::Unreadable);
        }
        if kind == u32::from_be_bytes(*b"TEXT") {
            return m.bytes(base + at + 8, len).ok_or(ScrapError::Unreadable);
        }
        at += 8 + len + (len & 1);
    }
    Err(ScrapError::NoText)
}

fn te_scrap(m: &mut Memory) -> Option<Vec<u8>> {
    let len = u32::from(m.word(TE_SCRAP_LENGTH)?);
    if len == 0 {
        return None;
    }
    let handle = m.long(TE_SCRAP_HANDLE)?;
    let at = m.deref(handle)?;
    m.bytes(at, len)
}

/// The key that types `c` on a US keyboard: its code and whether Shift is
/// held.
fn key(c: char) -> Option<(u8, bool)> {
    const PLAIN: &[(char, u8)] = &[
        ('a', 0x00),
        ('s', 0x01),
        ('d', 0x02),
        ('f', 0x03),
        ('h', 0x04),
        ('g', 0x05),
        ('z', 0x06),
        ('x', 0x07),
        ('c', 0x08),
        ('v', 0x09),
        ('b', 0x0B),
        ('q', 0x0C),
        ('w', 0x0D),
        ('e', 0x0E),
        ('r', 0x0F),
        ('y', 0x10),
        ('t', 0x11),
        ('1', 0x12),
        ('2', 0x13),
        ('3', 0x14),
        ('4', 0x15),
        ('6', 0x16),
        ('5', 0x17),
        ('=', 0x18),
        ('9', 0x19),
        ('7', 0x1A),
        ('-', 0x1B),
        ('8', 0x1C),
        ('0', 0x1D),
        (']', 0x1E),
        ('o', 0x1F),
        ('u', 0x20),
        ('[', 0x21),
        ('i', 0x22),
        ('p', 0x23),
        ('\n', RETURN),
        ('l', 0x25),
        ('j', 0x26),
        ('\'', 0x27),
        ('k', 0x28),
        (';', 0x29),
        ('\\', 0x2A),
        (',', 0x2B),
        ('/', 0x2C),
        ('n', 0x2D),
        ('m', 0x2E),
        ('.', 0x2F),
        ('\t', TAB),
        (' ', 0x31),
        ('`', 0x32),
    ];
    /// What Shift makes of a key: the shifted character, the plain one.
    const SHIFTED: &[(char, char)] = &[
        ('!', '1'),
        ('@', '2'),
        ('#', '3'),
        ('$', '4'),
        ('%', '5'),
        ('^', '6'),
        ('&', '7'),
        ('*', '8'),
        ('(', '9'),
        (')', '0'),
        ('_', '-'),
        ('+', '='),
        ('{', '['),
        ('}', ']'),
        ('|', '\\'),
        (':', ';'),
        ('"', '\''),
        ('<', ','),
        ('>', '.'),
        ('?', '/'),
        ('~', '`'),
    ];
    let plain = |c: char| PLAIN.iter().find(|k| k.0 == c).map(|k| k.1);
    if let Some(code) = plain(c) {
        return Some((code, false));
    }
    if c.is_ascii_uppercase() {
        return plain(c.to_ascii_lowercase()).map(|code| (code, true));
    }
    let base = SHIFTED.iter().find(|k| k.0 == c)?.1;
    plain(base).map(|code| (code, true))
}

/// The keys that type `text`, and how many of its characters no key
/// types. Line ends of every kind are one Return; typographic quotes,
/// dashes and spaces become their plain forms.
pub fn keys(text: &str) -> (Vec<(u8, bool)>, usize) {
    let mut out = Vec::new();
    let mut skipped = 0;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    for c in text.chars() {
        let plain: &str = match c {
            '\u{2018}' | '\u{2019}' => "'",
            '\u{201C}' | '\u{201D}' => "\"",
            '\u{2013}' | '\u{2014}' => "-",
            '\u{2026}' => "...",
            '\u{A0}' => " ",
            _ => "",
        };
        let before = out.len();
        if plain.is_empty() {
            out.extend(key(c));
        } else {
            out.extend(plain.chars().filter_map(key));
        }
        if out.len() == before {
            skipped += 1;
        }
    }
    (out, skipped)
}

/// Types a text on the Mac's keyboard, a step each frame.
#[derive(Default)]
pub struct Typist {
    queue: VecDeque<(u8, bool)>,
    /// The key held down, released on the next frame.
    held: Option<u8>,
    shift: bool,
}

impl Typist {
    /// Queue `text` (at most [`PASTE_LIMIT`] keys); gives the keys queued
    /// and the characters left out.
    pub fn paste(&mut self, text: &str) -> (usize, usize) {
        let (mut k, skipped) = keys(text);
        k.truncate(PASTE_LIMIT);
        let n = k.len();
        self.queue.extend(k);
        (n, skipped)
    }

    pub fn busy(&self) -> bool {
        self.held.is_some() || self.shift || !self.queue.is_empty()
    }

    /// Drop what is left and let go of the keys held.
    pub fn cancel(&mut self, key_event: &mut dyn FnMut(u8, bool)) {
        self.queue.clear();
        if let Some(code) = self.held.take() {
            key_event(code, false);
        }
        if std::mem::take(&mut self.shift) {
            key_event(SHIFT, false);
        }
    }

    /// One frame's step: a key goes down on one frame and up on the next,
    /// and Shift changes on a frame of its own.
    pub fn tick(&mut self, key_event: &mut dyn FnMut(u8, bool)) {
        if let Some(code) = self.held.take() {
            key_event(code, false);
            return;
        }
        let want_shift = self.queue.front().is_some_and(|k| k.1);
        if want_shift != self.shift {
            self.shift = want_shift;
            key_event(SHIFT, want_shift);
            return;
        }
        if let Some((code, _)) = self.queue.pop_front() {
            key_event(code, true);
            self.held = Some(code);
        }
    }
}

/// Frames over which the Mac's clipboard is read for one copy.
pub const POLL_FRAMES: u32 = 16;

/// One copy from the Mac, read on several frames in a row. The Scrap
/// Manager's globals belong to whichever program is running at the moment
/// of a reading, and under MultiFinder and Mac OS 8 and 9 a program in the
/// background (with an older clipboard, or none) runs now and then: on a
/// copy of a Mac OS 9.2.2 disk, 2 readings in 300 showed the Finder's empty
/// clipboard instead of SimpleText's. The commonest reading is the answer.
#[derive(Default)]
pub struct ScrapPoll {
    left: u32,
    seen: Vec<(Result<String, ScrapError>, u32)>,
}

impl ScrapPoll {
    pub fn start(&mut self) {
        self.left = POLL_FRAMES;
        self.seen.clear();
    }

    pub fn active(&self) -> bool {
        self.left > 0
    }

    /// One frame's reading; the answer with the last one.
    pub fn sample(
        &mut self,
        reading: Result<String, ScrapError>,
    ) -> Option<Result<String, ScrapError>> {
        if self.left == 0 {
            return None;
        }
        match self.seen.iter_mut().find(|s| s.0 == reading) {
            Some(s) => s.1 += 1,
            None => self.seen.push((reading, 1)),
        }
        self.left -= 1;
        if self.left == 0 {
            self.finish()
        } else {
            None
        }
    }

    /// The answer from the readings so far (text before an error when
    /// they are as common); `None` without a reading.
    pub fn finish(&mut self) -> Option<Result<String, ScrapError>> {
        self.left = 0;
        let seen = std::mem::take(&mut self.seen);
        seen.into_iter()
            .max_by_key(|(r, n)| (*n, r.is_ok()))
            .map(|(r, _)| r)
    }
}

/// The host's clipboard as text.
pub fn host_text() -> Result<String, String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .map_err(|e| e.to_string())
}

/// Put text on the host's clipboard.
pub fn set_host_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|e| e.to_string())
}

impl crate::App {
    /// F7: type the host's clipboard on the Mac's keyboard; while it is
    /// typing, stop.
    pub(crate) fn paste_to_mac(&mut self) {
        if self.typist.busy() {
            let mac = &mut self.mac;
            self.typist
                .cancel(&mut |code, down| mac.key_event(code, down));
            self.show_toast("Typing stopped".into());
            return;
        }
        let text = match host_text() {
            Ok(t) if !t.is_empty() => t,
            Ok(_) => return self.show_toast("The host's clipboard holds no text".into()),
            Err(e) => return self.show_toast(format!("The host's clipboard holds no text ({e})")),
        };
        let (typed, skipped) = self.typist.paste(&text);
        let mut note = format!("Typing {typed} characters into the Mac (F7 stops)");
        if skipped > 0 {
            note.push_str(&format!("; {skipped} cannot be typed and are left out"));
        }
        self.show_toast(note);
    }

    /// F6: the text on the Mac's clipboard to the host's, read over the
    /// next frames (see [`ScrapPoll`]); at once when the Mac is not running
    /// or the key is pressed again.
    pub(crate) fn copy_from_mac(&mut self) {
        let stopped = self.mac.powered_off() || self.mac.fault().is_some();
        if self.scrap_poll.active() || stopped {
            let reading = self.mac.scrap_text();
            self.scrap_poll.sample(reading);
            if let Some(answer) = self.scrap_poll.finish() {
                self.copied_from_mac(answer);
            }
        } else {
            self.scrap_poll.start();
        }
    }

    /// After a frame: the next reading of a copy in progress.
    pub(crate) fn poll_scrap(&mut self) {
        if self.scrap_poll.active() {
            let reading = self.mac.scrap_text();
            if let Some(answer) = self.scrap_poll.sample(reading) {
                self.copied_from_mac(answer);
            }
        }
    }

    fn copied_from_mac(&mut self, answer: Result<String, ScrapError>) {
        let note = match answer {
            Ok(text) => match set_host_text(&text) {
                Ok(()) => format!(
                    "Copied {} characters from the Mac's clipboard",
                    text.chars().count()
                ),
                Err(e) => format!("The host's clipboard could not be set: {e}"),
            },
            Err(e) => e.text().to_string(),
        };
        self.show_toast(note);
    }
}
