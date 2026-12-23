//! The debug drawer (View > Debug Console, F8): a console of what the
//! machine reports going wrong, and a live memory inspector. Hidden by
//! default. While it is closed the only cost is the probe, a few counter
//! comparisons a frame.
//!
//! The console is a ring of at most [`LOG_CAP`] entries, so a guest that
//! keeps failing the same way does not grow memory. The probe ([`Probe`])
//! looks at the diagnostics each machine already keeps (SCSI CHECK
//! CONDITIONs, ATA errors, accesses nothing answered, the Rage 128's packets
//! it did not draw, the floppy hooks' state, audio underruns) and logs what
//! is new since its last look.
//!
//! The memory inspector reads through [`Peek`], which every machine answers
//! from RAM, ROM and video memory only, with `&self`: looking at a device
//! register or a FIFO cannot pop it, clear an interrupt or change anything.
//! Device addresses show as `--`.

use std::collections::VecDeque;

/// Most entries the console keeps (the oldest go first).
pub const LOG_CAP: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// SCSI and ATA.
    Storage,
    Video,
    Audio,
    /// Accesses nothing answered, bus errors.
    Bus,
    /// ROM and HLE (the floppy driver hooks).
    Rom,
    Machine,
}

impl Category {
    fn tag(self) -> &'static str {
        match self {
            Category::Storage => "disk",
            Category::Video => "video",
            Category::Audio => "audio",
            Category::Bus => "bus",
            Category::Rom => "rom",
            Category::Machine => "mac",
        }
    }
}

/// Which entries the console shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    /// Warnings and errors.
    Problems,
    /// SCSI and ATA.
    Storage,
    VideoAudio,
}

impl Filter {
    pub const ALL: [Filter; 4] = [
        Filter::All,
        Filter::Problems,
        Filter::Storage,
        Filter::VideoAudio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Problems => "Warnings/Errors",
            Filter::Storage => "SCSI/ATA",
            Filter::VideoAudio => "Video/Audio",
        }
    }

    pub fn admits(self, e: &Entry) -> bool {
        match self {
            Filter::All => true,
            Filter::Problems => e.level >= Level::Warn,
            Filter::Storage => e.category == Category::Storage,
            Filter::VideoAudio => matches!(e.category, Category::Video | Category::Audio),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The emulated frame it was seen in.
    pub frame: u64,
    pub level: Level,
    pub category: Category,
    pub text: String,
    /// How many times it was reported in a row (1 for a single report); a
    /// repeat updates `frame` to the latest one instead of adding a line.
    pub count: u32,
}

impl Entry {
    pub fn line(&self) -> String {
        let level = match self.level {
            Level::Info => "    ",
            Level::Warn => "WARN",
            Level::Error => "ERR ",
        };
        let repeats = if self.count > 1 {
            format!("  (x{})", self.count)
        } else {
            String::new()
        };
        format!(
            "{:>7} {level} {:<5} {}{repeats}",
            self.frame,
            self.category.tag(),
            self.text
        )
    }

    /// Whether the console's search text admits it: every word must appear
    /// (ignoring case) and no word written `-word` may. `needle` is already
    /// lower-case.
    pub fn matches(&self, needle: &str) -> bool {
        let line = self.line().to_lowercase();
        needle
            .split_whitespace()
            .all(|w| match w.strip_prefix('-') {
                Some("") => true,
                Some(not) => !line.contains(not),
                None => line.contains(w),
            })
    }
}

/// The console's entries: a ring of at most [`LOG_CAP`].
#[derive(Debug, Default)]
pub struct Log {
    entries: VecDeque<Entry>,
    /// Entries pushed out at the front so far.
    dropped: u64,
}

impl Log {
    /// Add an entry; one identical to the newest (same level, category and
    /// text) only counts again and moves that entry's frame forward.
    pub fn push(&mut self, frame: u64, level: Level, category: Category, text: impl Into<String>) {
        let text = text.into();
        if let Some(last) = self
            .entries
            .back_mut()
            .filter(|l| l.level == level && l.category == category && l.text == text)
        {
            last.count = last.count.saturating_add(1);
            last.frame = frame;
            return;
        }
        if self.entries.len() >= LOG_CAP {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(Entry {
            frame,
            level,
            category,
            text,
            count: 1,
        });
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dropped = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The entries `filter` admits, oldest first.
    pub fn filtered(&self, filter: Filter) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| filter.admits(e))
    }
}

/// Unanswered accesses as each machine records them (append-only lists,
/// capped by the machine).
pub enum Unmapped<'a> {
    None,
    /// The 68k machines' bus errors: addresses.
    Faults68k(&'a [u32]),
    /// The Quadra's bus errors: (address, PC).
    FaultsPc(&'a [(u32, u32)]),
    /// The G3: (physical address, is a write).
    G3(&'a [(u32, bool)]),
    /// The G4: device accesses nothing answered.
    G4(&'a [ppc_g4::Access]),
    /// The Power Macintosh 8500: the first accesses nothing answered,
    /// ((address, size, write?), value written).
    Tnt(&'a std::collections::VecDeque<(ppc_tnt::Unmapped, u32)>),
}

impl Unmapped<'_> {
    fn len(&self) -> usize {
        match self {
            Unmapped::None => 0,
            Unmapped::Faults68k(v) => v.len(),
            Unmapped::FaultsPc(v) => v.len(),
            Unmapped::G3(v) => v.len(),
            Unmapped::G4(v) => v.len(),
            Unmapped::Tnt(v) => v.len(),
        }
    }

    fn describe(&self, i: usize) -> String {
        match self {
            Unmapped::None => String::new(),
            Unmapped::Faults68k(v) => format!("bus error at ${:08X}", v[i]),
            Unmapped::FaultsPc(v) => format!("bus error at ${:08X} (PC ${:08X})", v[i].0, v[i].1),
            Unmapped::G3(v) => format!(
                "unmapped {} at {:08X}",
                if v[i].1 { "write" } else { "read" },
                v[i].0
            ),
            Unmapped::G4(v) => {
                let a = &v[i];
                format!(
                    "unmapped {} of {} at {:08X}{}",
                    if a.write { "write" } else { "read" },
                    a.size,
                    a.pa,
                    if a.write {
                        format!(" ({:X})", a.value)
                    } else {
                        String::new()
                    }
                )
            }
            Unmapped::Tnt(v) => {
                let ((pa, size, write), value) = v[i];
                format!(
                    "unmapped {} of {size} at {pa:08X}{}",
                    if write { "write" } else { "read" },
                    if write {
                        format!(" ({value:X})")
                    } else {
                        String::new()
                    }
                )
            }
        }
    }
}

/// What the machine offers the probe this frame.
pub struct Sources<'a> {
    pub scsi: Option<&'a mac_devices::Ncr5380>,
    pub ata: Vec<&'a mac_devices::ata::AtaChannel>,
    pub unmapped: Unmapped<'a>,
    /// How many entries the machine keeps at most (after that nothing new
    /// is recorded, and the console says so once).
    pub unmapped_cap: usize,
    /// Rage 128 command packets that were not drawn.
    pub dropped_packets: &'a [Vec<u32>],
    /// The floppy driver hooks: `Some(on)` on the 68k machines that have
    /// them.
    pub hle: Option<bool>,
    pub fault: Option<&'static str>,
    /// Audio underruns and frames dropped (the host's output).
    pub audio: Option<(u64, u64)>,
}

impl Sources<'_> {
    pub fn empty() -> Sources<'static> {
        Sources {
            scsi: None,
            ata: Vec::new(),
            unmapped: Unmapped::None,
            unmapped_cap: 0,
            dropped_packets: &[],
            hle: None,
            fault: None,
            audio: None,
        }
    }
}

/// What has been reported already.
#[derive(Debug, Default)]
pub struct Probe {
    started: bool,
    scsi_checks: u64,
    ata_errors: Vec<u64>,
    unmapped: usize,
    packets: usize,
    fault: Option<&'static str>,
    audio: (u64, u64),
    /// The frame audio trouble was last reported in (at most once a second).
    audio_frame: u64,
}

/// SCSI/ATAPI sense keys by number.
fn sense_name(key: u8) -> &'static str {
    match key {
        0 => "no sense",
        1 => "recovered error",
        2 => "not ready",
        3 => "medium error",
        4 => "hardware error",
        5 => "illegal request",
        6 => "unit attention",
        7 => "data protect",
        8 => "blank check",
        0xB => "aborted command",
        _ => "sense",
    }
}

impl Probe {
    /// Start over (a new machine).
    pub fn reset(&mut self) {
        *self = Probe::default();
    }

    /// Log what is new in `s` since the last poll.
    pub fn poll(&mut self, s: &Sources<'_>, frame: u64, log: &mut Log) {
        if !self.started {
            self.started = true;
            if let Some(on) = s.hle {
                log.push(
                    frame,
                    Level::Info,
                    Category::Rom,
                    if on {
                        "floppy driver hooks (HLE) on: the ROM is the one they belong to"
                    } else {
                        "floppy driver hooks (HLE) off: another ROM, its own driver runs"
                    },
                );
            }
            // What was there before the drawer was looked at still counts.
            self.unmapped = 0;
        }
        if let Some(scsi) = s.scsi {
            let new = scsi.checks.saturating_sub(self.scsi_checks);
            let have = scsi.check_log.len() as u64;
            for &(id, op, key, asc) in scsi.check_log.iter().skip((have - new.min(have)) as usize) {
                // Unit attention after a disc change or reset is routine.
                let level = if key == 6 { Level::Info } else { Level::Warn };
                log.push(
                    frame,
                    level,
                    Category::Storage,
                    format!(
                        "SCSI ID {id}: command {op:02X} CHECK CONDITION, {} (key {key:X}, ASC {asc:02X})",
                        sense_name(key)
                    ),
                );
            }
            self.scsi_checks = scsi.checks;
        }
        self.ata_errors.resize(s.ata.len(), 0);
        for (n, ch) in s.ata.iter().enumerate() {
            let new = ch.error_count.saturating_sub(self.ata_errors[n]);
            let have = ch.errors.len() as u64;
            for &(unit, op, key, asc) in ch.errors.iter().skip((have - new.min(have)) as usize) {
                let text = if key == 0 && asc == 0 {
                    format!("ATA channel {n} drive {unit}: command {op:02X} aborted")
                } else if key == 0xFF {
                    format!(
                        "ATA channel {n} drive {unit}: a write (command {op:02X}) read back different from the disk image"
                    )
                } else {
                    format!(
                        "ATAPI channel {n} drive {unit}: packet {op:02X} failed, {} (key {key:X}, ASC {asc:02X})",
                        sense_name(key)
                    )
                };
                let level = if key == 6 { Level::Info } else { Level::Warn };
                log.push(frame, level, Category::Storage, text);
            }
            self.ata_errors[n] = ch.error_count;
        }
        let n = s.unmapped.len();
        if n < self.unmapped {
            // A new machine or a state load started the list again.
            self.unmapped = 0;
        }
        for i in self.unmapped..n {
            log.push(frame, Level::Warn, Category::Bus, s.unmapped.describe(i));
        }
        if n > self.unmapped && n >= s.unmapped_cap && s.unmapped_cap > 0 {
            log.push(
                frame,
                Level::Info,
                Category::Bus,
                format!("(the machine keeps only the first {n} such accesses)"),
            );
        }
        self.unmapped = n;
        let p = s.dropped_packets.len();
        if p < self.packets {
            self.packets = 0;
        }
        for pkt in &s.dropped_packets[self.packets..] {
            let head = pkt.first().copied().unwrap_or(0);
            log.push(
                frame,
                Level::Warn,
                Category::Video,
                format!(
                    "Rage 128: packet {:02X} ({} dwords) not drawn: {:08X?}",
                    (head >> 8) & 0xFF,
                    pkt.len(),
                    &pkt[..pkt.len().min(6)]
                ),
            );
        }
        self.packets = p;
        if s.fault != self.fault {
            if let Some(f) = s.fault {
                log.push(frame, Level::Error, Category::Machine, f);
            }
            self.fault = s.fault;
        }
        if let Some((under, dropped)) = s.audio {
            let (du, dd) = (
                under.saturating_sub(self.audio.0),
                dropped.saturating_sub(self.audio.1),
            );
            if (du > 0 || dd > 0) && frame >= self.audio_frame + 60 {
                log.push(
                    frame,
                    Level::Warn,
                    Category::Audio,
                    format!(
                        "sound output: {du} underruns, {dd} frames dropped since the last report (the Mac runs slower or faster than real time)"
                    ),
                );
                self.audio = (under, dropped);
                self.audio_frame = frame;
            }
        }
    }
}

/// Which addresses the inspector means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// The bus's physical addresses.
    #[default]
    Physical,
    /// The PowerPC's logical addresses, translated as its data accesses are
    /// now (without touching its translation cache or the page table).
    Virtual,
}

/// Side-effect-free reads of a machine's memory.
pub trait Peek {
    /// The byte at `addr`, if it is memory (RAM, ROM, video RAM); `None`
    /// for devices and for logical addresses that do not translate.
    fn peek8(&self, addr: u32, space: Space) -> Option<u8>;
    /// Whether logical addresses mean something (a PowerPC).
    fn has_virtual(&self) -> bool;
    /// Quick-jump targets: (label, address, space).
    fn presets(&self) -> Vec<(&'static str, u32, Space)>;
}

/// Bytes a row of the inspector shows.
pub const ROW_BYTES: u32 = 16;

/// One inspector row: the address, then `ROW_BYTES` bytes in hex and as
/// ASCII (`--` and a space for what is not memory).
pub fn hex_row(mem: &dyn Peek, addr: u32, space: Space) -> String {
    let bytes: Vec<Option<u8>> = (0..ROW_BYTES)
        .map(|k| mem.peek8(addr.wrapping_add(k), space))
        .collect();
    let mut s = format!("{addr:08X}  ");
    for (k, b) in bytes.iter().enumerate() {
        match b {
            Some(v) => s += &format!("{v:02X}"),
            None => s += "--",
        }
        s += if k == 7 { "  " } else { " " };
    }
    s += " ";
    for b in &bytes {
        s.push(match b {
            Some(v @ 0x20..=0x7E) => *v as char,
            Some(_) => '.',
            None => ' ',
        });
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Console,
    Memory,
}

/// The drawer's state (open or not, which tab, the inspector's position).
#[derive(Debug, Default)]
pub struct Drawer {
    pub open: bool,
    pub tab: Tab,
    pub filter: Filter,
    /// The console's search text (see [`Entry::matches`]).
    pub search: String,
    /// The inspector's first visible row address and its address space.
    pub address: u32,
    pub space: Space,
    /// The text of the address box.
    goto: String,
    /// Scroll to `address` at the next frame.
    jump: bool,
}

/// What the drawer reads while it draws.
pub struct DebugCtx<'a> {
    pub log: &'a Log,
    pub mem: &'a dyn Peek,
}

/// The inspector scrolls through one megabyte at a time (the whole 4 GB
/// would be more rows than a scroll offset can place exactly); buttons move
/// the window.
pub const WINDOW: u32 = 0x10_0000;
const ROWS: usize = (WINDOW / ROW_BYTES) as usize;

impl Drawer {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Show `addr` (rounded down to a row) at the top of the inspector.
    pub fn go_to(&mut self, addr: u32, space: Space) {
        self.address = addr & !(ROW_BYTES - 1);
        self.space = space;
        self.goto = format!("{:08X}", self.address);
        self.jump = true;
        self.tab = Tab::Memory;
    }

    /// Draw the drawer (a bottom panel) when it is open. The console's
    /// Clear button leaves as the menu id `debug.clear`.
    pub fn show(&mut self, root: &mut egui::Ui, d: &DebugCtx<'_>, out: &mut Vec<String>) {
        if !self.open {
            return;
        }
        egui::Panel::bottom("debug-drawer")
            .resizable(true)
            .default_size(220.0)
            .min_size(120.0)
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Console, "Console & Errors");
                    ui.selectable_value(&mut self.tab, Tab::Memory, "Memory");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close (F8)").clicked() {
                            self.open = false;
                        }
                    });
                });
                ui.separator();
                match self.tab {
                    Tab::Console => self.console(ui, d.log, out),
                    Tab::Memory => self.memory(ui, d.mem),
                }
            });
    }

    /// The console's visible entries: the filter, then the search text.
    pub fn rows<'a>(&self, log: &'a Log) -> Vec<&'a Entry> {
        let needle = self.search.trim().to_lowercase();
        log.filtered(self.filter)
            .filter(|e| needle.is_empty() || e.matches(&needle))
            .collect()
    }

    fn console(&mut self, ui: &mut egui::Ui, log: &Log, out: &mut Vec<String>) {
        ui.horizontal(|ui| {
            for f in Filter::ALL {
                ui.selectable_value(&mut self.filter, f, f.label());
            }
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search (-word hides)")
                    .desired_width(180.0),
            );
            if !self.search.is_empty() && ui.small_button("x").clicked() {
                self.search.clear();
            }
            ui.separator();
            if ui.button("Clear").clicked() {
                out.push("debug.clear".into());
            }
            ui.label(format!(
                "{} entries{}",
                log.len(),
                if log.dropped() > 0 {
                    format!(", {} older ones dropped", log.dropped())
                } else {
                    String::new()
                }
            ));
        });
        if log.is_empty() {
            ui.label("Nothing reported yet.");
        }
        let rows = self.rows(log);
        let h = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .stick_to_bottom(true)
            .show_rows(ui, h, rows.len(), |ui, range| {
                for e in &rows[range] {
                    let colour = match e.level {
                        Level::Error => egui::Color32::from_rgb(0xFF, 0x70, 0x70),
                        Level::Warn => egui::Color32::from_rgb(0xFF, 0xC8, 0x50),
                        Level::Info => ui.visuals().text_color(),
                    };
                    ui.label(egui::RichText::new(e.line()).monospace().color(colour));
                }
            });
    }

    fn memory(&mut self, ui: &mut egui::Ui, mem: &dyn Peek) {
        ui.horizontal(|ui| {
            ui.label("Address");
            let r = ui.add(egui::TextEdit::singleline(&mut self.goto).desired_width(80.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Ok(a) = u32::from_str_radix(
                    self.goto
                        .trim()
                        .trim_start_matches(['$', '#'])
                        .trim_start_matches("0x"),
                    16,
                ) {
                    let space = self.space;
                    self.go_to(a, space);
                }
            }
            if mem.has_virtual() {
                ui.selectable_value(&mut self.space, Space::Physical, "Physical");
                ui.selectable_value(&mut self.space, Space::Virtual, "Virtual");
            }
            ui.separator();
            for (label, addr, space) in mem.presets() {
                if ui.button(label).clicked() {
                    self.go_to(addr, space);
                }
            }
        });
        let base = self.address & !(WINDOW - 1);
        ui.horizontal(|ui| {
            let space = self.space;
            if ui.button("\u{25B2} 1 MB").clicked() {
                self.go_to(base.wrapping_sub(WINDOW), space);
            }
            if ui.button("\u{25BC} 1 MB").clicked() {
                self.go_to(base.wrapping_add(WINDOW), space);
            }
            ui.label(format!(
                "{:08X}-{:08X} {}  (-- : a device or nothing; read without side effects)",
                base,
                base.wrapping_add(WINDOW - 1),
                if space == Space::Virtual {
                    "logical"
                } else {
                    "physical"
                }
            ));
        });
        let base = self.address & !(WINDOW - 1);
        let h = ui.text_style_height(&egui::TextStyle::Monospace);
        let mut area = egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt(base);
        let jumped = std::mem::take(&mut self.jump);
        if jumped {
            let row = ((self.address - base) / ROW_BYTES) as f32;
            area = area.vertical_scroll_offset(row * (h + ui.spacing().item_spacing.y));
        }
        let space = self.space;
        // Only the visible rows are read and laid out.
        let shown = area.show_rows(ui, h, ROWS, |ui, range| {
            let first = range.start;
            for row in range {
                let addr = base.wrapping_add(row as u32 * ROW_BYTES);
                ui.label(egui::RichText::new(hex_row(mem, addr, space)).monospace());
            }
            first
        });
        if !jumped {
            self.address = base.wrapping_add(shown.inner as u32 * ROW_BYTES);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_the_newest_2000_entries() {
        let mut log = Log::default();
        for k in 0..LOG_CAP as u64 + 500 {
            log.push(k, Level::Info, Category::Machine, format!("entry {k}"));
        }
        assert_eq!(log.len(), LOG_CAP);
        assert_eq!(log.dropped(), 500);
        let first = log.filtered(Filter::All).next().unwrap();
        assert_eq!(first.text, "entry 500");
        log.clear();
        assert!(log.is_empty());
        assert_eq!(log.dropped(), 0);
    }

    #[test]
    fn filters_pick_their_categories_and_levels() {
        let mut log = Log::default();
        log.push(1, Level::Info, Category::Rom, "hooks on");
        log.push(2, Level::Warn, Category::Storage, "check condition");
        log.push(3, Level::Info, Category::Storage, "unit attention");
        log.push(4, Level::Warn, Category::Video, "packet");
        log.push(5, Level::Warn, Category::Audio, "underrun");
        log.push(6, Level::Error, Category::Machine, "fault");
        log.push(7, Level::Warn, Category::Bus, "unmapped");
        let frames = |f: Filter| log.filtered(f).map(|e| e.frame).collect::<Vec<_>>();
        assert_eq!(frames(Filter::All), [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(frames(Filter::Problems), [2, 4, 5, 6, 7]);
        assert_eq!(frames(Filter::Storage), [2, 3]);
        assert_eq!(frames(Filter::VideoAudio), [4, 5]);
    }

    #[test]
    fn repeats_of_the_newest_entry_only_count() {
        let mut log = Log::default();
        log.push(1, Level::Warn, Category::Audio, "15 underruns");
        log.push(2, Level::Warn, Category::Audio, "15 underruns");
        log.push(3, Level::Warn, Category::Audio, "15 underruns");
        log.push(4, Level::Warn, Category::Audio, "3 underruns");
        log.push(5, Level::Warn, Category::Storage, "3 underruns");
        log.push(6, Level::Warn, Category::Storage, "3 underruns");
        let got: Vec<_> = log
            .filtered(Filter::All)
            .map(|e| (e.frame, e.count, e.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (3, 3, "15 underruns"),
                (4, 1, "3 underruns"),
                (6, 2, "3 underruns")
            ]
        );
        let first = log.filtered(Filter::All).next().unwrap();
        assert!(
            first.line().ends_with("15 underruns  (x3)"),
            "{}",
            first.line()
        );
    }

    #[test]
    fn the_search_needs_every_word_and_hides_minus_words() {
        let mut log = Log::default();
        log.push(
            1,
            Level::Warn,
            Category::Audio,
            "sound output: 15 underruns",
        );
        log.push(2, Level::Warn, Category::Storage, "ATAPI packet 5A failed");
        log.push(3, Level::Warn, Category::Storage, "ATA command EC aborted");
        let mut d = Drawer::default();
        let frames = |d: &Drawer| d.rows(&log).iter().map(|e| e.frame).collect::<Vec<_>>();
        assert_eq!(frames(&d), [1, 2, 3], "an empty search shows everything");
        d.search = "atapi".into();
        assert_eq!(frames(&d), [2], "case is ignored");
        d.search = "ata failed".into();
        assert_eq!(frames(&d), [2]);
        d.search = "-underruns".into();
        assert_eq!(frames(&d), [2, 3]);
        d.search = "WARN -disk".into();
        assert_eq!(frames(&d), [1], "the level and tag are searchable too");
        d.search = "  -  ".into();
        assert_eq!(frames(&d), [1, 2, 3], "a lone minus hides nothing");
        d.filter = Filter::Storage;
        d.search = "aborted".into();
        assert_eq!(frames(&d), [3], "the search narrows the filter");
    }

    #[test]
    fn the_drawer_starts_hidden_and_toggles() {
        let mut d = Drawer::default();
        assert!(!d.open, "hidden by default");
        d.toggle();
        assert!(d.open);
        d.toggle();
        assert!(!d.open);
        d.go_to(0x1234_5678, Space::Virtual);
        assert_eq!(
            (d.address, d.space, d.tab),
            (0x1234_5670, Space::Virtual, Tab::Memory)
        );
    }

    #[test]
    fn the_probe_logs_only_what_is_new() {
        let mut scsi = mac_devices::Ncr5380::default();
        scsi.check_log.push_back((3, 0x28, 2, 0x3A));
        scsi.checks = 1;
        let faults = vec![0x50F0_0000_u32];
        let packets = vec![vec![0xC000_9F00u32, 1, 2]];
        let mut probe = Probe::default();
        let mut log = Log::default();
        fn src<'a>(
            scsi: &'a mac_devices::Ncr5380,
            faults: &'a [u32],
            packets: &'a [Vec<u32>],
        ) -> Sources<'a> {
            Sources {
                scsi: Some(scsi),
                unmapped: Unmapped::Faults68k(faults),
                unmapped_cap: 64,
                dropped_packets: packets,
                hle: Some(true),
                ..Sources::empty()
            }
        }
        probe.poll(&src(&scsi, &faults, &packets), 1, &mut log);
        let texts: Vec<String> = log.filtered(Filter::All).map(|e| e.text.clone()).collect();
        assert_eq!(texts.len(), 4, "{texts:?}");
        assert!(texts[0].contains("HLE) on"));
        assert!(texts[1].contains("SCSI ID 3: command 28 CHECK CONDITION, not ready"));
        assert!(texts[2].contains("bus error at $50F00000"));
        assert!(texts[3].contains("packet 9F"));
        // Nothing new: nothing logged.
        probe.poll(&src(&scsi, &faults, &packets), 2, &mut log);
        assert_eq!(log.len(), 4);
        // One more check condition.
        scsi.check_log.push_back((0, 0x2A, 7, 0x27));
        scsi.checks = 2;
        probe.poll(&src(&scsi, &faults, &packets), 3, &mut log);
        assert_eq!(log.len(), 5);
        assert!(log
            .filtered(Filter::Storage)
            .last()
            .unwrap()
            .text
            .contains("data protect"));
    }

    use crate::machine::Mac;

    /// The SE: RAM and ROM through `peek8`, devices not; a peek of the ROM
    /// space leaves the overlay alone (a real read there switches it off).
    #[test]
    fn peeks_on_a_compact_mac_change_nothing() {
        let mut m = mac_classic::Mac68k::new(mac_classic::Model::Se, vec![0xA5; 0x4_0000], 1 << 20);
        m.bus.ram[0x100] = 0x42;
        m.bus.overlay = true;
        let mac = Mac::Compact(Box::new(m));
        assert_eq!(mac.peek8(0x40_0010, Space::Physical), Some(0xA5));
        assert_eq!(
            mac.peek8(0x100, Space::Physical),
            Some(0xA5),
            "the ROM overlay"
        );
        let Mac::Compact(m) = &mac else {
            unreachable!()
        };
        assert!(m.bus.overlay, "the peek left the overlay on");
        // VIA, SCC, IWM, SCSI: not read.
        for a in [0xEF_E1FE, 0x9F_FFF8, 0xDF_E1FF, 0x58_0000] {
            assert_eq!(mac.peek8(a, Space::Physical), None, "{a:X}");
        }
        let mut mac = mac;
        if let Mac::Compact(m) = &mut mac {
            m.bus.overlay = false;
        }
        assert_eq!(mac.peek8(0x100, Space::Physical), Some(0x42));
        assert!(!mac.has_virtual());
    }

    /// The Quadra 700: the DAFB's video RAM is memory, its registers and
    /// the I/O block are not.
    #[test]
    fn peeks_on_the_quadra_see_video_ram_not_registers() {
        let mut q = mac_classic::quadra700::Quadra700::new(vec![0x5A; 0x10_0000], 8 << 20);
        q.bus.dafb.vram[0x20] = 0x77;
        q.bus.ram[0x20_0000] = 0x11;
        let mac = Mac::Quadra(Box::new(q));
        assert_eq!(mac.peek8(0xF900_0020, Space::Physical), Some(0x77));
        // At power-on the ROM overlays the start of RAM (as a read sees it).
        assert_eq!(mac.peek8(0x1000, Space::Physical), Some(0x5A));
        assert_eq!(mac.peek8(0x20_0000, Space::Physical), Some(0x11));
        assert_eq!(
            mac.peek8(0xF980_0000, Space::Physical),
            None,
            "DAFB registers"
        );
        assert_eq!(mac.peek8(0x5000_0000, Space::Physical), None, "VIA1");
    }

    /// The G3: physical and translated reads; the translation does not set
    /// the page table entry's referenced bit or fill the processor's
    /// translation cache (a real access does both).
    #[test]
    fn peeks_on_a_power_mac_translate_without_side_effects() {
        let mut g = crate::g3::G3Machine::new(&vec![0; 0x40_0000], 64).expect("G3");
        let (cpu, bus) = (&mut g.g3.cpu, &mut g.g3.bus);
        // A 64 KB hashed page table at 0x10000; segment 0's VSID 0x123;
        // logical page 5 -> physical 0x30000, read/write.
        cpu.sdr1 = 0x0001_0000;
        cpu.sr[0] = 0x123;
        cpu.msr |= ppc_core::msr::DR;
        cpu.flush_tlb();
        let hash = (0x123u32 & 0x7_FFFF) ^ 5;
        let pteg = 0x0001_0000 | ((hash << 6) & 0xFFFF);
        let w0 = 0x8000_0000u32 | 0x123 << 7;
        bus.ram[pteg as usize..pteg as usize + 4].copy_from_slice(&w0.to_be_bytes());
        let w1 = 0x0003_0000u32 | 2;
        bus.ram[pteg as usize + 4..pteg as usize + 8].copy_from_slice(&w1.to_be_bytes());
        bus.ram[0x3_0004] = 0x99;
        let misses = cpu.tlb_misses;
        let mac = Mac::G3(Box::new(g));
        assert!(mac.has_virtual());
        assert_eq!(mac.peek8(0x5004, Space::Virtual), Some(0x99));
        assert_eq!(mac.peek8(0x3_0004, Space::Physical), Some(0x99));
        assert_eq!(mac.peek8(0x6004, Space::Virtual), None, "no translation");
        assert_eq!(mac.peek8(0xF300_0000, Space::Physical), None, "Heathrow");
        let Mac::G3(mut g) = mac else { unreachable!() };
        let pte1 = |g: &crate::g3::G3Machine| {
            let b = &g.g3.bus.ram[pteg as usize + 4..pteg as usize + 8];
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        };
        assert_eq!(pte1(&g), w1, "the referenced bit stayed clear");
        assert_eq!(
            g.g3.cpu.tlb_misses, misses,
            "the translation cache was not used"
        );
        // The processor's own translation does set it.
        let pa =
            g.g3.cpu
                .translate(&mut g.g3.bus, 0x5004, ppc_core::Access::Read);
        assert_eq!(pa, Some(0x3_0004));
        assert_eq!(pte1(&g), w1 | 0x100);
        assert_eq!(g.g3.cpu.tlb_misses, misses + 1);
    }

    /// The G4: RAM through `peek8`, the device space not.
    #[test]
    fn peeks_on_the_g4_read_ram_only() {
        let p = ppc_g4::presets::preset("g4-sawtooth-450").unwrap();
        let mut g = crate::g4::G4Machine::new(&vec![0; 0x10_0000], p).expect("G4");
        g.g4.bus.ram[0x824..0x828].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        let mac = Mac::G4(Box::new(g));
        assert_eq!(mac.peek8(0x825, Space::Physical), Some(0x34));
        // Translation is off: logical is physical.
        assert_eq!(mac.peek8(0x826, Space::Virtual), Some(0x56));
        assert_eq!(mac.peek8(0x8000_0000, Space::Physical), None, "PCI space");
        let screen = mac
            .presets()
            .into_iter()
            .find(|p| p.0.starts_with("Screen"))
            .unwrap();
        assert_eq!(screen.1, 0x1234_5678, "ScrnBase read through the peek");
    }

    struct Fake;
    impl Peek for Fake {
        fn peek8(&self, addr: u32, _: Space) -> Option<u8> {
            (addr < 0x20).then_some(addr as u8 + b'A')
        }
        fn has_virtual(&self) -> bool {
            false
        }
        fn presets(&self) -> Vec<(&'static str, u32, Space)> {
            Vec::new()
        }
    }

    #[test]
    fn a_row_shows_hex_ascii_and_gaps() {
        assert_eq!(
            hex_row(&Fake, 0x10, Space::Physical),
            "00000010  51 52 53 54 55 56 57 58  59 5A 5B 5C 5D 5E 5F 60  QRSTUVWXYZ[\\]^_`"
        );
        let r = hex_row(&Fake, 0x18, Space::Physical);
        assert!(r.contains("59 5A 5B 5C 5D 5E 5F 60  -- --"), "{r}");
        assert!(r.ends_with("YZ[\\]^_`        "), "{r:?}");
    }
}
