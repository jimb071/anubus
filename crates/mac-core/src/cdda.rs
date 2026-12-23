//! Compact discs with audio tracks: the table of contents, minutes,
//! seconds and frames, the audio of a disc read frame by frame, and cue
//! sheets (`.cue` with its `.bin` files) as a mixed-mode disc's image.
//!
//! A disc's logical blocks (LBA) count frames of 1/75 s from the start of
//! the first track; MSF addresses count from the start of the disc, whose
//! first 150 frames (two seconds) are the first track's pre-gap: MSF =
//! LBA + 150. An audio frame is 2352 bytes: 588 stereo samples of 16 bits
//! at 44,100 Hz, little-endian, left first.
//!
//! A cue sheet gives each track's mode and where its index 1 (and index
//! 0) is in its file; a `PREGAP` adds silence that is not in the file. The
//! first data track becomes the disc's data, as 2048-byte blocks (the
//! user data of each `MODE1/2352` or `MODE2/2352` frame, or the frames of a
//! `MODE1/2048` track as they are), which is what the Mac's CD-ROM driver
//! reads; the audio tracks stay in their files and are read as they play.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Bytes in a raw frame (an audio frame, or a data sector with its
/// headers).
pub const FRAME: usize = 2352;
/// Frames in a second.
pub const FRAMES_PER_SECOND: u32 = 75;
/// The first track's pre-gap: MSF 00:02:00.
pub const PREGAP: u32 = 150;

/// An LBA as minutes, seconds and frames (MSF = LBA + 150).
pub fn lba_to_msf(lba: u32) -> [u8; 3] {
    let f = lba + PREGAP;
    [
        (f / (60 * FRAMES_PER_SECOND)).min(255) as u8,
        (f / FRAMES_PER_SECOND % 60) as u8,
        (f % FRAMES_PER_SECOND) as u8,
    ]
}

/// Minutes, seconds and frames as an LBA (before the first track: 0).
pub fn msf_to_lba(m: u8, s: u8, f: u8) -> u32 {
    (u32::from(m) * 60 * FRAMES_PER_SECOND + u32::from(s) * FRAMES_PER_SECOND + u32::from(f))
        .saturating_sub(PREGAP)
}

/// A duration `mm:ss:ff` (as cue sheets write them) in frames.
fn parse_msf(s: &str) -> Option<u32> {
    let mut it = s.split(':').map(|p| p.trim().parse::<u32>().ok());
    let (m, sec, f) = (it.next()??, it.next()??, it.next()??);
    if it.next().is_some() || sec >= 60 || f >= FRAMES_PER_SECOND {
        return None;
    }
    Some((m * 60 + sec) * FRAMES_PER_SECOND + f)
}

/// One track of the table of contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TocTrack {
    pub number: u8,
    /// The LBA of its index 1.
    pub start: u32,
    pub audio: bool,
}

impl TocTrack {
    /// The Q sub-channel's ADR and control nibbles: ADR 1 (position), and
    /// control 4 for data, 0 for two-channel audio without pre-emphasis.
    pub fn adr_control(&self) -> u8 {
        if self.audio {
            0x10
        } else {
            0x14
        }
    }
}

/// A disc's table of contents: its tracks in order and the lead-out.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Toc {
    pub tracks: Vec<TocTrack>,
    pub lead_out: u32,
}

impl Toc {
    /// A disc of one data track of `blocks` frames.
    pub fn data_only(blocks: u32) -> Toc {
        Toc {
            tracks: vec![TocTrack {
                number: 1,
                start: 0,
                audio: false,
            }],
            lead_out: blocks,
        }
    }

    pub fn first(&self) -> u8 {
        self.tracks.first().map_or(1, |t| t.number)
    }

    pub fn last(&self) -> u8 {
        self.tracks.last().map_or(1, |t| t.number)
    }

    /// The track `lba` is in (before the lead-out).
    pub fn track_at(&self, lba: u32) -> Option<&TocTrack> {
        if lba >= self.lead_out {
            return None;
        }
        self.tracks.iter().rev().find(|t| t.start <= lba)
    }

    pub fn track(&self, number: u8) -> Option<&TocTrack> {
        self.tracks.iter().find(|t| t.number == number)
    }

    /// Where track `number` ends: the next track's start, or the lead-out.
    pub fn track_end(&self, number: u8) -> u32 {
        self.tracks
            .iter()
            .find(|t| t.number > number)
            .map_or(self.lead_out, |t| t.start)
    }

    /// READ TOC format 0 (SCSI-2 and ATAPI): the header (length, first and
    /// last track), then a descriptor for each track from `start_track` on
    /// and the lead-out (track `0xAA`), addresses as MSF when `msf`. `None`
    /// when `start_track` is past the last track (and not the lead-out's
    /// `0xAA`): the command fails.
    pub fn read_toc(&self, msf: bool, start_track: u8) -> Option<Vec<u8>> {
        if start_track > self.last() && start_track != 0xAA {
            return None;
        }
        let address = |lba: u32| -> [u8; 4] {
            if msf {
                let [m, s, f] = lba_to_msf(lba);
                [0, m, s, f]
            } else {
                lba.to_be_bytes()
            }
        };
        let mut d = vec![0, 0, self.first(), self.last()];
        for t in self
            .tracks
            .iter()
            .filter(|t| start_track != 0xAA && t.number >= start_track)
        {
            d.extend_from_slice(&[0, t.adr_control(), t.number, 0]);
            d.extend_from_slice(&address(t.start));
        }
        let lead_control = self.tracks.last().map_or(0x14, TocTrack::adr_control);
        d.extend_from_slice(&[0, lead_control, 0xAA, 0]);
        d.extend_from_slice(&address(self.lead_out));
        let len = (d.len() - 2) as u16;
        d[..2].copy_from_slice(&len.to_be_bytes());
        Some(d)
    }
}

/// Where a run of a disc's audio frames is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    /// The LBA of the first frame, and how many.
    lba: u32,
    frames: u32,
    /// The file (an index in the disc's files) and the byte offset of the
    /// first frame in it.
    file: usize,
    offset: u64,
    /// The samples are big-endian (a cue sheet's `MOTOROLA` file).
    big_endian: bool,
}

/// Where the audio comes from.
#[derive(Clone)]
enum Frames {
    /// Files read as they play (opened when first read).
    Files(Arc<Vec<Mutex<FileSlot>>>),
    /// The frames in memory (tests, and discs built in memory).
    Memory(Arc<Vec<u8>>),
}

struct FileSlot {
    path: PathBuf,
    file: Option<std::fs::File>,
}

/// A disc's audio: its table of contents and its audio frames. Cheap to
/// clone (the frames are shared).
#[derive(Clone)]
pub struct AudioDisc {
    pub toc: Toc,
    spans: Vec<Span>,
    frames: Frames,
}

impl std::fmt::Debug for AudioDisc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioDisc")
            .field("toc", &self.toc)
            .field("spans", &self.spans.len())
            .finish()
    }
}

impl AudioDisc {
    /// A disc whose audio frames are `pcm` (2352 bytes a frame, little-
    /// endian), the first at LBA `first`, with table of contents `toc`.
    pub fn in_memory(toc: Toc, first: u32, pcm: Vec<u8>) -> AudioDisc {
        let frames = (pcm.len() / FRAME) as u32;
        AudioDisc {
            toc,
            spans: vec![Span {
                lba: first,
                frames,
                file: 0,
                offset: 0,
                big_endian: false,
            }],
            frames: Frames::Memory(Arc::new(pcm)),
        }
    }

    /// Whether any track is audio.
    pub fn has_audio(&self) -> bool {
        self.toc.tracks.iter().any(|t| t.audio)
    }

    /// The audio frame at `lba` into `out` (2352 bytes, little-endian
    /// samples): silence where the disc has none (a pre-gap, a data
    /// track) or the file cannot be read.
    pub fn read_frame(&self, lba: u32, out: &mut [u8; FRAME]) {
        out.fill(0);
        let Some(span) = self
            .spans
            .iter()
            .find(|s| (s.lba..s.lba + s.frames).contains(&lba))
        else {
            return;
        };
        let at = span.offset + u64::from(lba - span.lba) * FRAME as u64;
        match &self.frames {
            Frames::Memory(m) => {
                if let Some(f) = m.get(at as usize..at as usize + FRAME) {
                    out.copy_from_slice(f);
                }
            }
            Frames::Files(files) => {
                use std::io::{Read, Seek, SeekFrom};
                let Some(slot) = files.get(span.file) else {
                    return;
                };
                let Ok(mut slot) = slot.lock() else {
                    return;
                };
                if slot.file.is_none() {
                    slot.file = std::fs::File::open(&slot.path).ok();
                }
                let Some(file) = slot.file.as_mut() else {
                    return;
                };
                if file.seek(SeekFrom::Start(at)).is_err() || file.read_exact(out).is_err() {
                    out.fill(0);
                }
            }
        }
        if span.big_endian {
            for pair in out.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
        }
    }
}

/// A cue sheet's disc: the data track's blocks of 2048 bytes (empty when
/// the disc has none), and the whole disc's audio.
pub struct CueDisc {
    pub data: Vec<u8>,
    pub audio: AudioDisc,
}

/// One track of a cue sheet as parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CueTrack {
    number: u8,
    /// Bytes a frame in its file: 2352 (raw) or 2048.
    sector: usize,
    audio: bool,
    /// Offset of the user data in a frame (16 for mode 1, 24 for mode 2
    /// form 1, 0 for 2048-byte frames).
    user: usize,
    file: usize,
    big_endian: bool,
    index0: Option<u32>,
    index1: Option<u32>,
    pregap: u32,
    postgap: u32,
}

/// A parsed cue sheet: its files (as written) and tracks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CueSheet {
    pub files: Vec<String>,
    tracks: Vec<CueTrack>,
}

/// Split a cue sheet line into words, a quoted string being one.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

impl CueSheet {
    /// Parse a cue sheet's text.
    pub fn parse(text: &str) -> Result<CueSheet, String> {
        let mut files: Vec<String> = Vec::new();
        let mut kinds: Vec<bool> = Vec::new(); // big-endian
        let mut tracks: Vec<CueTrack> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let w = words(line);
            let Some(cmd) = w.first() else {
                continue;
            };
            let err = |what: &str| format!("cue sheet line {}: {what}", n + 1);
            match cmd.to_ascii_uppercase().as_str() {
                "FILE" => {
                    let name = w.get(1).ok_or_else(|| err("FILE without a name"))?;
                    let kind = w.get(2).map_or("BINARY".into(), |k| k.to_ascii_uppercase());
                    let big = match kind.as_str() {
                        "BINARY" => false,
                        "MOTOROLA" => true,
                        other => return Err(err(&format!("file type {other} is not supported"))),
                    };
                    files.push(name.clone());
                    kinds.push(big);
                }
                "TRACK" => {
                    let file = files
                        .len()
                        .checked_sub(1)
                        .ok_or_else(|| err("TRACK before FILE"))?;
                    let number: u8 = w
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .filter(|&t| (1..=99).contains(&t))
                        .ok_or_else(|| err("bad track number"))?;
                    let mode = w.get(2).map(|m| m.to_ascii_uppercase()).unwrap_or_default();
                    let (sector, audio, user) = match mode.as_str() {
                        "AUDIO" => (FRAME, true, 0),
                        "MODE1/2352" => (FRAME, false, 16),
                        "MODE2/2352" => (FRAME, false, 24),
                        "MODE1/2048" => (2048, false, 0),
                        other => return Err(err(&format!("track mode {other} is not supported"))),
                    };
                    if tracks.last().is_some_and(|t| t.number >= number) {
                        return Err(err("track numbers must go up"));
                    }
                    tracks.push(CueTrack {
                        number,
                        sector,
                        audio,
                        user,
                        file,
                        big_endian: kinds[file],
                        index0: None,
                        index1: None,
                        pregap: 0,
                        postgap: 0,
                    });
                }
                "INDEX" => {
                    let t = tracks.last_mut().ok_or_else(|| err("INDEX before TRACK"))?;
                    let k: u32 = w
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| err("bad index number"))?;
                    let at = w
                        .get(2)
                        .and_then(|s| parse_msf(s))
                        .ok_or_else(|| err("bad index time"))?;
                    match k {
                        0 => t.index0 = Some(at),
                        1 => t.index1 = Some(at),
                        _ => {}
                    }
                }
                "PREGAP" | "POSTGAP" => {
                    let t = tracks.last_mut().ok_or_else(|| err("gap before TRACK"))?;
                    let at = w
                        .get(1)
                        .and_then(|s| parse_msf(s))
                        .ok_or_else(|| err("bad gap length"))?;
                    if cmd.eq_ignore_ascii_case("PREGAP") {
                        t.pregap = at;
                    } else {
                        t.postgap = at;
                    }
                }
                _ => {}
            }
        }
        if tracks.is_empty() {
            return Err("cue sheet: no tracks".into());
        }
        if let Some(t) = tracks.iter().find(|t| t.index1.is_none()) {
            return Err(format!("cue sheet: track {} has no INDEX 01", t.number));
        }
        for (f, name) in files.iter().enumerate() {
            let sizes: Vec<usize> = tracks
                .iter()
                .filter(|t| t.file == f)
                .map(|t| t.sector)
                .collect();
            if sizes.windows(2).any(|p| p[0] != p[1]) {
                return Err(format!(
                    "cue sheet: {name} mixes frame sizes in one file (not supported)"
                ));
            }
        }
        Ok(CueSheet { files, tracks })
    }

    /// The disc this sheet describes, with its files of `lengths` bytes
    /// (in the sheet's order): the table of contents, and for each track
    /// its first LBA, frames and where they are. Errors when a track lies
    /// past its file's end.
    fn layout(&self, lengths: &[u64]) -> Result<(Toc, Vec<Placed>), String> {
        let mut out = Vec::new();
        let mut toc = Toc::default();
        // Frames before the current file (its own and the gaps not in
        // files).
        let mut base = 0u32;
        let mut gaps = 0u32;
        for f in 0..self.files.len() {
            let len = *lengths
                .get(f)
                .ok_or("cue sheet: a file's length is missing")?;
            let in_file: Vec<usize> = (0..self.tracks.len())
                .filter(|&k| self.tracks[k].file == f)
                .collect();
            let Some(&first) = in_file.first() else {
                continue;
            };
            let sector = self.tracks[first].sector as u64;
            let file_frames = (len / sector) as u32;
            for (j, &k) in in_file.iter().enumerate() {
                let t = &self.tracks[k];
                gaps += t.pregap;
                let i1 = t.index1.expect("checked in parse");
                let end = in_file
                    .get(j + 1)
                    .map(|&n| {
                        let next = &self.tracks[n];
                        next.index0.unwrap_or(next.index1.expect("checked"))
                    })
                    .unwrap_or(file_frames);
                if i1 > end || end > file_frames {
                    return Err(format!(
                        "cue sheet: track {} lies past the end of {}",
                        t.number, self.files[f]
                    ));
                }
                let lba = base + gaps + i1;
                toc.tracks.push(TocTrack {
                    number: t.number,
                    start: lba,
                    audio: t.audio,
                });
                out.push((k, lba, end - i1, u64::from(i1) * sector));
                gaps += t.postgap;
            }
            base += file_frames;
        }
        toc.lead_out = base + gaps;
        Ok((toc, out))
    }
}

/// Where a track of a cue sheet lies: (its index in the sheet, the LBA of
/// its index 1, its frames from index 1, the byte offset of index 1 in its
/// file).
type Placed = (usize, u32, u32, u64);

/// Load the disc a cue sheet describes: its files are found next to it.
pub fn load_cue(path: &Path) -> Result<CueDisc, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sheet = CueSheet::parse(&text)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let paths: Vec<PathBuf> = sheet.files.iter().map(|f| dir.join(f)).collect();
    let mut lengths = Vec::new();
    for p in &paths {
        let m = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        lengths.push(m.len());
    }
    let (toc, tracks) = sheet.layout(&lengths)?;
    let mut spans = Vec::new();
    let mut data = Vec::new();
    for &(k, lba, frames, offset) in &tracks {
        let t = &sheet.tracks[k];
        if t.audio {
            spans.push(Span {
                lba,
                frames,
                file: t.file,
                offset,
                big_endian: t.big_endian,
            });
        } else if data.is_empty() {
            data = read_data_track(&paths[t.file], offset, frames, t.sector, t.user)?;
        }
    }
    let slots = paths
        .into_iter()
        .map(|path| Mutex::new(FileSlot { path, file: None }))
        .collect();
    Ok(CueDisc {
        data,
        audio: AudioDisc {
            toc,
            spans,
            frames: Frames::Files(Arc::new(slots)),
        },
    })
}

/// The user data (2048 bytes a frame) of `frames` frames of `sector` bytes
/// at `offset` in `path`, each frame's data at `user`.
fn read_data_track(
    path: &Path,
    offset: u64,
    frames: u32,
    sector: usize,
    user: usize,
) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let n = frames as usize;
    if sector == 2048 {
        let mut data = vec![0u8; n * 2048];
        f.read_exact(&mut data)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(data);
    }
    let mut data = Vec::with_capacity(n * 2048);
    let mut buf = vec![0u8; sector * 256];
    let mut left = n;
    while left > 0 {
        let k = left.min(256);
        f.read_exact(&mut buf[..k * sector])
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for frame in buf[..k * sector].chunks_exact(sector) {
            data.extend_from_slice(&frame[user..user + 2048]);
        }
        left -= k;
    }
    Ok(data)
}

/// Whether `path` names a cue sheet (by its extension).
pub fn is_cue(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Quake II CD's sheet as it comes: a data track and audio tracks
    /// in one file, the first audio track after a pre-gap not in the file.
    const QUAKE: &str = r#"FILE "Quake.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    PREGAP 00:02:00
    INDEX 01 42:33:39
  TRACK 03 AUDIO
    INDEX 01 46:04:24
"#;

    #[test]
    fn msf_and_lba_convert_both_ways() {
        assert_eq!(lba_to_msf(0), [0, 2, 0]);
        assert_eq!(msf_to_lba(0, 2, 0), 0);
        assert_eq!(msf_to_lba(0, 0, 10), 0, "the pre-gap is before LBA 0");
        for lba in [1u32, 74, 75, 4499, 4500, 191_664, 333_000] {
            let [m, s, f] = lba_to_msf(lba);
            assert_eq!(msf_to_lba(m, s, f), lba);
        }
        assert_eq!(parse_msf("42:33:39"), Some((42 * 60 + 33) * 75 + 39));
        assert_eq!(parse_msf("00:60:00"), None);
        assert_eq!(parse_msf("00:00:75"), None);
    }

    #[test]
    fn a_mixed_mode_sheet_lays_out_its_tracks_after_the_pregap() {
        let sheet = CueSheet::parse(QUAKE).unwrap();
        assert_eq!(sheet.files, ["Quake.bin"]);
        let t2 = (42 * 60 + 33) * 75 + 39;
        let t3 = (46 * 60 + 4) * 75 + 24;
        let file_frames = t3 + 1000;
        let (toc, tracks) = sheet.layout(&[u64::from(file_frames) * 2352]).unwrap();
        assert_eq!(
            toc.tracks,
            [
                TocTrack {
                    number: 1,
                    start: 0,
                    audio: false
                },
                TocTrack {
                    number: 2,
                    start: t2 + 150,
                    audio: true
                },
                TocTrack {
                    number: 3,
                    start: t3 + 150,
                    audio: true
                },
            ]
        );
        assert_eq!(toc.lead_out, file_frames + 150);
        // The data track runs to the second track's index 1 in the file;
        // the third track to the file's end.
        assert_eq!(tracks[0], (0, 0, t2, 0));
        assert_eq!(tracks[2], (2, t3 + 150, 1000, u64::from(t3) * 2352));
        assert_eq!(toc.track_at(t2 + 149).map(|t| t.number), Some(1));
        assert_eq!(toc.track_at(t2 + 150).map(|t| t.number), Some(2));
        assert_eq!(toc.track_at(file_frames + 150), None, "the lead-out");
        assert_eq!(toc.track_end(2), t3 + 150);
        assert_eq!(toc.track_end(3), toc.lead_out);
    }

    #[test]
    fn read_toc_gives_every_track_and_the_lead_out() {
        let toc = Toc {
            tracks: vec![
                TocTrack {
                    number: 1,
                    start: 0,
                    audio: false,
                },
                TocTrack {
                    number: 2,
                    start: 1000,
                    audio: true,
                },
            ],
            lead_out: 5000,
        };
        let d = toc.read_toc(false, 0).unwrap();
        assert_eq!(&d[..4], &[0, 26, 1, 2]);
        assert_eq!(&d[4..12], &[0, 0x14, 1, 0, 0, 0, 0, 0]);
        assert_eq!(&d[12..20], &[0, 0x10, 2, 0, 0, 0, 0x03, 0xE8]);
        assert_eq!(&d[20..28], &[0, 0x10, 0xAA, 0, 0, 0, 0x13, 0x88]);
        // MSF, from track 2.
        let d = toc.read_toc(true, 2).unwrap();
        assert_eq!(&d[..4], &[0, 18, 1, 2]);
        let [m, s, f] = lba_to_msf(1000);
        assert_eq!(&d[4..12], &[0, 0x10, 2, 0, 0, m, s, f]);
        assert_eq!(d[14], 0xAA);
        // The lead-out alone; past the last track: refused.
        assert_eq!(toc.read_toc(false, 0xAA).unwrap().len(), 12);
        assert!(toc.read_toc(false, 3).is_none());
        // A data-only disc as the drives always answered.
        let d = Toc::data_only(200).read_toc(false, 0).unwrap();
        assert_eq!(
            d,
            [0, 18, 1, 1, 0, 0x14, 1, 0, 0, 0, 0, 0, 0, 0x14, 0xAA, 0, 0, 0, 0, 200]
        );
    }

    #[test]
    fn bad_sheets_are_refused_with_a_reason() {
        for (text, what) in [
            ("TRACK 01 AUDIO\nINDEX 01 00:00:00", "before FILE"),
            ("FILE \"a.wav\" WAVE\nTRACK 01 AUDIO", "WAVE"),
            ("FILE \"a\" BINARY\nTRACK 01 MODE2/2336\n", "MODE2/2336"),
            ("FILE \"a\" BINARY\nTRACK 01 AUDIO\n", "no INDEX 01"),
            ("FILE \"a\" BINARY\n", "no tracks"),
            (
                "FILE \"a\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:01:00",
                "mixes frame sizes",
            ),
        ] {
            let e = CueSheet::parse(text).unwrap_err();
            assert!(e.contains(what), "{text:?}: {e}");
        }
        let sheet = CueSheet::parse(QUAKE).unwrap();
        assert!(sheet
            .layout(&[2352 * 100])
            .unwrap_err()
            .contains("past the end"));
    }

    /// A disc made on disk: a mode 1 data track of 3 frames, a pre-gap, an
    /// audio track of 2 frames in a second (big-endian) file. The data
    /// comes out as 2048-byte blocks; the audio frames read back in
    /// little-endian order, silence in the gap.
    #[test]
    fn a_cue_sheet_and_its_files_load_as_data_and_audio() {
        let dir = crate::fixtures::ScratchDir::new("cdda");
        let mut data = Vec::new();
        for k in 0..3u8 {
            let mut frame = vec![0xEEu8; FRAME];
            frame[16..16 + 2048].fill(k + 1);
            data.extend(frame);
        }
        std::fs::write(dir.path().join("data.bin"), &data).unwrap();
        let mut audio = Vec::new();
        for k in 0..2 * FRAME / 2 {
            audio.extend_from_slice(&(k as i16).to_be_bytes());
        }
        std::fs::write(dir.path().join("music.bin"), &audio).unwrap();
        let cue = "FILE \"data.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n\
                   FILE \"music.bin\" MOTOROLA\n  TRACK 02 AUDIO\n    PREGAP 00:00:10\n    INDEX 01 00:00:00\n";
        let path = dir.path().join("disc.cue");
        std::fs::write(&path, cue).unwrap();
        assert!(is_cue(&path));
        let disc = load_cue(&path).unwrap();
        assert_eq!(disc.data.len(), 3 * 2048);
        assert!(disc.data[..2048].iter().all(|&b| b == 1));
        assert!(disc.data[4096..].iter().all(|&b| b == 3));
        let toc = &disc.audio.toc;
        assert_eq!(
            toc.tracks[1],
            TocTrack {
                number: 2,
                start: 3 + 10,
                audio: true
            }
        );
        assert_eq!(toc.lead_out, 3 + 10 + 2);
        assert!(disc.audio.has_audio());
        let mut f = [0u8; FRAME];
        disc.audio.read_frame(13, &mut f);
        assert_eq!(i16::from_le_bytes([f[2], f[3]]), 1);
        disc.audio.read_frame(14, &mut f);
        assert_eq!(i16::from_le_bytes([f[0], f[1]]), (FRAME / 2) as i16);
        disc.audio.read_frame(5, &mut f);
        assert!(f.iter().all(|&b| b == 0), "the gap is silent");
    }
}
