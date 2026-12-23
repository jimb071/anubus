//! The status strip under the emulated screen: live speed, load, disk
//! activity and serial/network state, drawn with an 8x8 bitmap font.

use font8x8::legacy::BASIC_LEGACY;
use std::time::{Duration, Instant};

/// The Macintosh's frame rate (Hz).
pub const MAC_FPS: f64 = 60.15;

/// The arrows of the network field (drawn from `ARROWS`; the font is ASCII).
pub const UP: char = '↑';
pub const DOWN: char = '↓';
const ARROWS: [[u8; 8]; 2] = [
    [0x18, 0x3C, 0x7E, 0x18, 0x18, 0x18, 0x18, 0x00],
    [0x18, 0x18, 0x18, 0x18, 0x7E, 0x3C, 0x18, 0x00],
];

/// Bytes a second, short: `0`, `850`, `39K`, `1.2M`.
fn rate(bytes: u64) -> String {
    match bytes {
        0..=999 => bytes.to_string(),
        1000..=9_999 => format!("{:.1}K", bytes as f64 / 1000.0),
        10_000..=999_999 => format!("{}K", bytes / 1000),
        _ => format!("{:.1}M", bytes as f64 / 1e6),
    }
}

/// Text and bar background colours (0x00RRGGBB).
const BAR_BG: u32 = 0x0028_2830;
const TEXT: u32 = 0x00C8_C8C8;
const ACTIVE: u32 = 0x0060_F070;
const DIM: u32 = 0x0080_8088;

/// Counters sampled each time the window redraws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// 512-byte sectors (read, written) for floppy drive 1 and 2.
    pub fd: [(u64, u64); 2],
    /// Blocks (read, written) on the hard disks (the SCSI bus, or the
    /// Power Macs' ATA disks).
    pub scsi: (u64, u64),
    /// Blocks (read, written) on a CD-ROM drive counted apart (the Power
    /// Macs' ATAPI drive); `None`: no such drive.
    pub cd: Option<(u64, u64)>,
    /// Frames the SCC has transmitted on channel A and B.
    pub scc_tx: [u32; 2],
    /// LocalTalk over UDP when it is on: (port, frames sent, frames
    /// received, other instances heard from).
    pub net: Option<(u16, u64, u64, u32)>,
    /// Ethernet through the NAT when it is connected (the Power Macs):
    /// bytes the Mac sent and bytes it was given, so far.
    pub eth: Option<(u64, u64)>,
    /// Printer capture: (bytes received, jobs saved, receiving now). `None`
    /// when capture is off.
    pub prn: Option<(u64, u32, bool)>,
}

/// Everything the strip shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub fps: f64,
    /// Emulated speed relative to a real Mac, in percent.
    pub speed: f64,
    /// Share of the wall-clock time spent emulating, in percent.
    pub load: f64,
    pub now: Counters,
    /// Counters one second earlier, to tell which devices are active.
    pub before: Counters,
    pub fd_present: [bool; 2],
    /// A machine without a floppy drive (the G4): no FD items.
    pub no_floppy: bool,
    pub paused: bool,
    /// The Mac shut itself down (Special > Shut Down).
    pub off: bool,
    /// The emulated screen's size in pixels, as the Mac set it (0 x 0:
    /// not shown).
    pub screen: (u32, u32),
    /// The Power Macs' instruction rate (millions a guest second), which
    /// the desktop moves with the host time to spare; `None` elsewhere.
    pub mips: Option<u32>,
}

/// Measures frame rate and emulation load over one-second windows.
pub struct Meter {
    start: Instant,
    frames: u64,
    busy: Duration,
    pub stats: Stats,
}

impl Meter {
    pub fn new(frames: u64) -> Meter {
        Meter {
            start: Instant::now(),
            frames,
            busy: Duration::ZERO,
            stats: Stats::default(),
        }
    }

    /// Time spent running the emulator since the last [`Meter::update`].
    pub fn add_busy(&mut self, d: Duration) {
        self.busy += d;
    }

    /// Close the one-second window when it is over; true when `stats` changed.
    pub fn update(&mut self, now: Instant, frames: u64, counters: Counters) -> bool {
        let dt = now.duration_since(self.start);
        if dt < Duration::from_secs(1) {
            return false;
        }
        let secs = dt.as_secs_f64();
        self.stats.fps = frames.saturating_sub(self.frames) as f64 / secs;
        self.stats.speed = self.stats.fps / MAC_FPS * 100.0;
        self.stats.load = (self.busy.as_secs_f64() / secs * 100.0).min(100.0);
        self.stats.before = self.stats.now;
        self.stats.now = counters;
        self.start = now;
        self.frames = frames;
        self.busy = Duration::ZERO;
        true
    }
}

fn disk(present: bool, r: u64, w: u64) -> String {
    if present {
        format!("R{r}/W{w}")
    } else {
        "-".to_string()
    }
}

/// The strip's text as (segment, active) pairs; active segments light up.
pub fn segments(s: &Stats) -> Vec<(String, bool)> {
    let fd = |i: usize| {
        (
            format!(
                "FD{} {}",
                i + 1,
                disk(s.fd_present[i], s.now.fd[i].0, s.now.fd[i].1)
            ),
            s.now.fd[i] != s.before.fd[i],
        )
    };
    // Ethernet when it is connected, LocalTalk over UDP when that is on,
    // both when both are.
    let lt = s.now.net.map(|(port, tx, rx, peers)| {
        (
            format!(":{port} tx{tx} rx{rx} p{peers}"),
            (tx, rx) != s.before.net.map_or((0, 0), |n| (n.1, n.2)),
        )
    });
    // (The counters are sampled a second apart: the difference is the
    // speed, up from the Mac and down to it.)
    let eth = s.now.eth.map(|(tx, rx)| {
        let (tx0, rx0) = s.before.eth.unwrap_or((tx, rx));
        let (up, down) = (tx.saturating_sub(tx0), rx.saturating_sub(rx0));
        (
            format!("{UP}{} {DOWN}{}", rate(up), rate(down)),
            up + down > 0,
        )
    });
    let net = match (eth, lt) {
        (None, None) => ("NET off".to_string(), false),
        (Some(e), None) => (format!("NET {}", e.0), e.1),
        (None, Some(l)) => (format!("NET {}", l.0), l.1),
        (Some(e), Some(l)) => (format!("NET {} LT {}", e.0, l.0), e.1 || l.1),
    };
    let prn = match s.now.prn {
        None => ("PRN off".to_string(), false),
        Some((_, jobs, true)) => (format!("PRN receiving ({jobs} saved)"), true),
        Some((bytes, jobs, false)) if jobs == 0 && bytes == 0 => ("PRN idle".to_string(), false),
        Some((_, jobs, false)) => (format!("PRN {jobs} saved"), false),
    };
    let mut out = vec![
        (
            if s.off {
                "SHUT DOWN - safe to quit".to_string()
            } else if s.paused {
                "STOPPED".to_string()
            } else {
                format!("{:.0}fps {:.0}%", s.fps, s.speed)
            },
            !s.paused,
        ),
        (
            match s.mips {
                Some(m) => format!("CPU {:.0}% {m} MIPS", s.load),
                None => format!("CPU {:.0}%", s.load),
            },
            false,
        ),
    ];
    if s.screen.0 > 0 && s.screen.1 > 0 {
        out.push((format!("{}x{}", s.screen.0, s.screen.1), false));
    }
    if !s.no_floppy {
        out.extend([fd(0), fd(1)]);
    }
    out.push((
        format!("HD {}", disk(true, s.now.scsi.0, s.now.scsi.1)),
        s.now.scsi != s.before.scsi,
    ));
    if let Some((r, _)) = s.now.cd {
        // A CD is read only: the reads are what moves.
        out.push((format!("CD R{r}"), s.now.cd != s.before.cd));
    }
    out.extend([
        net,
        prn,
        (
            format!("SER A tx{}", s.now.scc_tx[0]),
            s.now.scc_tx[0] != s.before.scc_tx[0],
        ),
    ]);
    out
}

/// Height of the strip for text drawn at `scale` (1 or 2).
pub fn bar_height(scale: u32) -> u32 {
    8 * scale + 6 * scale
}

/// Text scale that suits a window `width` pixels wide.
pub fn text_scale(width: u32) -> u32 {
    if width >= 1500 {
        2
    } else {
        1
    }
}

/// A pixel buffer with a row stride.
struct Canvas<'a> {
    buf: &'a mut [u32],
    stride: u32,
    height: u32,
}

impl Canvas<'_> {
    /// Draw `ch` with its top-left corner at (x, y), each font pixel being
    /// `scale` x `scale` pixels. Pixels outside the buffer are dropped.
    fn glyph(&mut self, x: u32, y: u32, ch: char, scale: u32, c: u32) {
        let rows = match ch {
            UP => &ARROWS[0],
            DOWN => &ARROWS[1],
            c if c.is_ascii() => &BASIC_LEGACY[c as usize],
            _ => &BASIC_LEGACY[b'?' as usize],
        };
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..8u32 {
                if bits >> rx & 1 == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (px, py) = (x + rx * scale + dx, y + ry as u32 * scale + dy);
                        if px < self.stride && py < self.height {
                            self.buf[(py * self.stride + px) as usize] = c;
                        }
                    }
                }
            }
        }
    }
}

/// Draw the strip into the bottom `bar_h` rows of a `stride` x `height`
/// buffer. Text that does not fit is cut off at the right edge.
pub fn draw(buf: &mut [u32], stride: u32, height: u32, s: &Stats, scale: u32) {
    let bar_h = bar_height(scale).min(height);
    let top = height - bar_h;
    for y in top..height {
        buf[(y * stride) as usize..((y + 1) * stride) as usize].fill(BAR_BG);
    }
    let mut canvas = Canvas {
        buf,
        stride,
        height,
    };
    let mut x = 6 * scale;
    let y = top + 3 * scale;
    for (text, active) in segments(s) {
        let colour = if active { ACTIVE } else { TEXT };
        for ch in text.chars() {
            canvas.glyph(x, y, ch, scale, colour);
            x += 8 * scale;
        }
        // Separator.
        canvas.glyph(x + 4 * scale, y, '|', scale, DIM);
        x += 16 * scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_reports_fps_speed_and_load_after_a_second() {
        let t0 = Instant::now();
        let mut m = Meter::new(0);
        m.start = t0;
        m.add_busy(Duration::from_millis(250));
        assert!(!m.update(t0 + Duration::from_millis(400), 24, Counters::default()));
        assert!(m.update(t0 + Duration::from_secs(1), 60, Counters::default()));
        assert!((m.stats.fps - 60.0).abs() < 0.01);
        assert!((m.stats.speed - 99.75).abs() < 0.1);
        assert!((m.stats.load - 25.0).abs() < 0.01);
        // The next window starts fresh.
        assert!(m.update(t0 + Duration::from_secs(3), 180, Counters::default()));
        assert!((m.stats.fps - 60.0).abs() < 0.01);
        assert_eq!(m.stats.load, 0.0);
    }

    #[test]
    fn segments_show_disk_counters_and_activity() {
        let mut s = Stats {
            fps: 60.2,
            speed: 100.0,
            load: 12.4,
            fd_present: [true, false],
            ..Stats::default()
        };
        s.now.fd[0] = (12, 3);
        s.now.scsi = (340, 20);
        s.now.net = Some((9501, 4, 3, 1));
        s.now.prn = Some((120, 2, false));
        let text: Vec<String> = segments(&s).into_iter().map(|x| x.0).collect();
        assert_eq!(text[0], "60fps 100%");
        assert_eq!(text[1], "CPU 12%");
        assert_eq!(text[2], "FD1 R12/W3");
        assert_eq!(text[3], "FD2 -");
        assert_eq!(text[4], "HD R340/W20");
        assert_eq!(text[5], "NET :9501 tx4 rx3 p1");
        assert_eq!(text[6], "PRN 2 saved");
        assert_eq!(text[7], "SER A tx0");
        let active: Vec<bool> = segments(&s).into_iter().map(|x| x.1).collect();
        assert_eq!(active, [true, false, true, false, true, true, false, false]);
        let off = Stats::default();
        let t = segments(&off);
        assert_eq!((t[5].0.as_str(), t[6].0.as_str()), ("NET off", "PRN off"));
        // Ethernet through the NAT shows as the network too: the speed up
        // and down over the last second, lit while bytes move, alone or
        // beside LocalTalk.
        let mut e = Stats::default();
        e.now.eth = Some((121_200, 2_039_000));
        e.before.eth = Some((120_000, 2_000_000));
        assert_eq!(segments(&e)[5], ("NET ↑1.2K ↓39K".to_string(), true));
        e.before.eth = e.now.eth;
        assert_eq!(segments(&e)[5], ("NET ↑0 ↓0".to_string(), false));
        e.now.net = Some((9501, 4, 3, 1));
        assert_eq!(segments(&e)[5].0, "NET ↑0 ↓0 LT :9501 tx4 rx3 p1");
        assert_eq!(
            [0, 850, 1234, 39_400, 1_250_000].map(rate),
            ["0", "850", "1.2K", "39K", "1.2M"]
        );
        s.now.prn = Some((5, 0, true));
        assert_eq!(
            segments(&s)[6],
            ("PRN receiving (0 saved)".to_string(), true)
        );
        s.now.prn = Some((0, 0, false));
        assert_eq!(segments(&s)[6].0, "PRN idle");
        s.paused = true;
        assert_eq!(segments(&s)[0].0, "STOPPED");
        s.off = true;
        assert_eq!(
            segments(&s)[0],
            ("SHUT DOWN - safe to quit".to_string(), false)
        );
        s.off = false;
        // The screen's size follows the load once it is known.
        s.screen = (1024, 768);
        let t = segments(&s);
        assert_eq!((t[2].0.as_str(), t[2].1), ("1024x768", false));
        assert_eq!(t[3].0, "FD1 R12/W3");
        assert_eq!(t.len(), 9);
        // A Power Mac's CD-ROM drive: after the hard disk, lit while it
        // reads.
        s.before.cd = Some((10, 0));
        s.now.cd = Some((250, 0));
        let t = segments(&s);
        assert_eq!((t[6].0.as_str(), t[6].1), ("CD R250", true));
        assert_eq!(t.len(), 10);
        s.before.cd = s.now.cd;
        assert!(!segments(&s)[6].1, "idle");
        // A machine without a floppy drive (the G4) shows no FD items:
        // the screen's size, then the hard disk.
        s.no_floppy = true;
        let t = segments(&s);
        assert_eq!(t[3].0, "HD R340/W20");
        assert!(t.iter().all(|x| !x.0.starts_with("FD")));
        assert_eq!(t.len(), 8);
    }

    #[test]
    fn drawing_fills_the_strip_and_stays_inside_the_buffer() {
        let (w, h) = (300u32, 40u32);
        let mut buf = vec![0u32; (w * h) as usize];
        draw(&mut buf, w, h, &Stats::default(), 1);
        let bar_h = bar_height(1);
        assert!(
            buf[..((h - bar_h) * w) as usize].iter().all(|&p| p == 0),
            "only the strip"
        );
        assert!(buf[((h - bar_h) * w) as usize..].contains(&BAR_BG));
        assert!(buf.iter().any(|&p| p == TEXT || p == ACTIVE), "text drawn");
        // A strip taller than the buffer and tiny widths must not panic.
        let mut tiny = vec![0u32; 20 * 10];
        draw(&mut tiny, 20, 10, &Stats::default(), 2);
    }

    /// The font stores the leftmost pixel in the lowest bit: an 'F' has a
    /// top bar starting at the left edge of its cell.
    #[test]
    fn glyphs_are_drawn_the_right_way_round() {
        let mut buf = vec![0u32; 8 * 8];
        Canvas {
            buf: &mut buf,
            stride: 8,
            height: 8,
        }
        .glyph(0, 0, 'F', 1, 1);
        assert_eq!(buf[0], 1, "top-left pixel of the bar");
        assert_eq!(buf[6], 1, "bar is seven pixels wide");
        assert_eq!(buf[7], 0);
        // Nothing is drawn in the cell's right-hand margin.
        assert!((1..7).all(|y| buf[y * 8 + 7] == 0));
        // Scaling doubles it.
        let mut big = vec![0u32; 16 * 16];
        Canvas {
            buf: &mut big,
            stride: 16,
            height: 16,
        }
        .glyph(0, 0, 'F', 2, 1);
        assert!(big[0] == 1 && big[1] == 1 && big[16] == 1 && big[12] == 1 && big[14] == 0);
    }

    #[test]
    fn text_scale_follows_the_window_width() {
        assert_eq!(text_scale(512), 1);
        assert_eq!(text_scale(1024), 1);
        assert_eq!(text_scale(1920), 2);
        assert!(bar_height(2) > bar_height(1));
    }
}
