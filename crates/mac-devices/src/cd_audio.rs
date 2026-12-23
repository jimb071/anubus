//! A CD-ROM drive's audio player, shared by the SCSI drive (`scsi`) and
//! the ATAPI drive (`ata`): the SCSI-2 / MMC audio commands, READ TOC of a
//! disc with audio tracks, READ SUB-CHANNEL's position, and the samples
//! it plays, mixed into the machine's sound by the host
//! ([`CdPlayer::mix`]).
//!
//! The commands: PLAY AUDIO (10) and (12) (`0x45`, `0xA5`), PLAY AUDIO MSF
//! (`0x47`), PLAY AUDIO TRACK/INDEX (`0x48`), PAUSE/RESUME (`0x4B`), STOP
//! PLAY/SCAN (`0x4E`), READ SUB-CHANNEL (`0x42`) and READ TOC (`0x43`,
//! formats 0, 1 and 2). A real drive's analogue audio goes to the Mac's
//! sound input through a cable; here the samples are added to what the
//! Mac's sound hardware plays, at the drive's volume (the audio control
//! page, `0x0E`, of MODE SELECT).
//!
//! Playing goes on in the time of the samples drawn: 44,100 stereo
//! samples a second of the disc's, as many as the machine's sound has
//! drawn at its own rate. The position is in the save state; the disc's
//! audio is not (the drive has it again when the disc is put back in).

use mac_core::cdda::{lba_to_msf, msf_to_lba, AudioDisc, Toc, FRAME};

/// Sense data: key, additional code, qualifier.
pub type Sense = (u8, u8, u8);
const NOT_READY: Sense = (2, 0x3A, 0);
const LBA_RANGE: Sense = (5, 0x21, 0);
const BAD_FIELD: Sense = (5, 0x24, 0);
/// Command sequence error (PAUSE/RESUME with nothing playing).
const SEQUENCE: Sense = (5, 0x2C, 0);
/// Illegal mode for this track (PLAY on a data track).
const NOT_AUDIO: Sense = (5, 0x64, 0);

/// Stereo samples in a frame.
const SAMPLES: u32 = (FRAME / 4) as u32;
/// The disc's sample rate.
const RATE: u64 = 44_100;

/// What the player is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Play {
    #[default]
    Idle,
    Playing,
    Paused,
    /// The play ended at its end address (reported once).
    Completed,
    /// Stopped by an error (reported once).
    Error,
}

/// What a command comes to.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// Data for the host (already cut to its allocation length).
    Data(Vec<u8>),
    /// Good status, no data.
    Done,
    /// CHECK CONDITION with this sense.
    Check(Sense),
}

/// A drive's audio player.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CdPlayer {
    pub state: Play,
    /// The frame playing (or where it stopped), and where the play ends.
    pub pos: u32,
    pub end: u32,
    /// The next sample in the frame (0 to 587).
    sample: u32,
    /// The resampler's place between two of the disc's samples, in units
    /// of 1/rate of an output sample.
    phase: u64,
    /// Output port volumes, left and right (0 to 255).
    pub volume: [u8; 2],
    /// The disc's audio (not in a save state).
    #[serde(skip)]
    pub disc: Option<AudioDisc>,
    /// The frame read last.
    #[serde(skip)]
    cache: Option<(u32, Box<[u8; FRAME]>)>,
}

impl Default for CdPlayer {
    fn default() -> Self {
        CdPlayer {
            state: Play::Idle,
            pos: 0,
            end: 0,
            sample: 0,
            phase: 0,
            volume: [255, 255],
            disc: None,
            cache: None,
        }
    }
}

fn be16(c: &[u8], i: usize) -> usize {
    usize::from(c[i]) << 8 | usize::from(c[i + 1])
}

fn be32(c: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]])
}

/// Frames as minutes, seconds and frames (a relative address: no pre-gap).
fn frames_msf(n: u32) -> [u8; 3] {
    [
        (n / 4500).min(255) as u8,
        (n / 75 % 60) as u8,
        (n % 75) as u8,
    ]
}

impl CdPlayer {
    /// A disc with audio went in (or `None`: out, or one without audio).
    pub fn set_disc(&mut self, disc: Option<AudioDisc>) {
        self.disc = disc.filter(AudioDisc::has_audio);
        self.state = Play::Idle;
        self.pos = 0;
        self.end = 0;
        self.sample = 0;
        self.cache = None;
    }

    /// Whether the drive plays (a disc with audio tracks is in).
    pub fn has_disc(&self) -> bool {
        self.disc.is_some()
    }

    pub fn playing(&self) -> bool {
        self.state == Play::Playing
    }

    /// The audio control page (`0x0E`, without its two header bytes) of
    /// MODE SELECT: the volumes of output ports 0 and 1.
    pub fn set_audio_page(&mut self, page: &[u8]) {
        if page.len() >= 10 {
            self.volume = [page[7], page[9]];
        }
    }

    /// The audio control page for MODE SENSE (with its header): ports 0
    /// and 1 to channels 0 and 1 at their volumes, 75 frames a second.
    pub fn audio_page(&self) -> [u8; 16] {
        [
            0x0E,
            0x0E,
            0x04,
            0,
            0,
            0,
            0,
            75,
            1,
            self.volume[0],
            2,
            self.volume[1],
            0,
            0,
            0,
            0,
        ]
    }

    /// The audio status of READ SUB-CHANNEL; a completed or failed play is
    /// reported once, then no status.
    fn audio_status(&mut self) -> u8 {
        match self.state {
            Play::Playing => 0x11,
            Play::Paused => 0x12,
            Play::Completed => {
                self.state = Play::Idle;
                0x13
            }
            Play::Error => {
                self.state = Play::Idle;
                0x14
            }
            Play::Idle => 0x15,
        }
    }

    /// Start playing frames `start..end`.
    fn play(&mut self, start: u32, end: u32) -> Reply {
        let Some(disc) = &self.disc else {
            return Reply::Check(NOT_READY);
        };
        let toc = &disc.toc;
        if end > toc.lead_out || start > end {
            return Reply::Check(LBA_RANGE);
        }
        if start == end {
            return Reply::Done;
        }
        match toc.track_at(start) {
            Some(t) if t.audio => {}
            Some(_) => return Reply::Check(NOT_AUDIO),
            None => return Reply::Check(LBA_RANGE),
        }
        self.pos = start;
        self.end = end;
        self.sample = 0;
        self.phase = 0;
        self.state = Play::Playing;
        Reply::Done
    }

    /// An audio command (`cdb`, the command or packet bytes); `None` when
    /// `cdb` is not one, or (READ TOC) when the drive has no audio disc,
    /// for the drive's own handling.
    pub fn command(&mut self, cdb: &[u8]) -> Option<Reply> {
        let c = |i: usize| cdb.get(i).copied().unwrap_or(0);
        let cdb: [u8; 12] = std::array::from_fn(c);
        let cdb = &cdb[..];
        Some(match cdb[0] {
            // READ TOC, with an audio disc.
            0x43 => {
                let disc = self.disc.as_ref()?;
                let msf = cdb[1] & 2 != 0;
                let format = (cdb[2] & 0x0F).max(cdb[9] >> 6);
                let d = match format {
                    0 => disc.toc.read_toc(msf, cdb[6]),
                    1 => Some(session_info(&disc.toc, msf)),
                    2 => Some(full_toc(&disc.toc)),
                    _ => None,
                };
                match d {
                    Some(mut d) => {
                        d.truncate(be16(cdb, 7));
                        Reply::Data(d)
                    }
                    None => Reply::Check(BAD_FIELD),
                }
            }
            // READ SUB-CHANNEL
            0x42 => {
                let msf = cdb[1] & 2 != 0;
                let subq = cdb[2] & 0x40 != 0;
                let format = cdb[3];
                let status = if self.disc.is_some() {
                    self.audio_status()
                } else {
                    0x15
                };
                let mut d = vec![0, status, 0, 0];
                if subq {
                    match format {
                        1 => d.extend(self.position(msf)),
                        // Media catalogue number, track ISRC: not valid.
                        2 | 3 => {
                            let mut v = vec![0u8; 20];
                            v[0] = format;
                            if format == 3 {
                                v[2] = cdb[6];
                            }
                            d.extend(v);
                        }
                        _ => return Some(Reply::Check(BAD_FIELD)),
                    }
                }
                let len = (d.len() - 4) as u16;
                d[2..4].copy_from_slice(&len.to_be_bytes());
                d.truncate(be16(cdb, 7));
                Reply::Data(d)
            }
            // PLAY AUDIO (10) and (12): from an LBA (all ones: from where
            // it is), a length.
            0x45 | 0xA5 => {
                let start = match be32(cdb, 2) {
                    u32::MAX => self.pos,
                    lba => lba,
                };
                let len = if cdb[0] == 0x45 {
                    be16(cdb, 7) as u32
                } else {
                    be32(cdb, 6)
                };
                self.play(start, start.saturating_add(len))
            }
            // PLAY AUDIO MSF: from (all ones: from where it is) and to.
            0x47 => {
                let start = if cdb[3..6] == [0xFF; 3] {
                    self.pos
                } else {
                    msf_to_lba(cdb[3], cdb[4], cdb[5])
                };
                let end = msf_to_lba(cdb[6], cdb[7], cdb[8]);
                if end < start {
                    return Some(Reply::Check(BAD_FIELD));
                }
                self.play(start, end)
            }
            // PLAY AUDIO TRACK/INDEX: from the start of a track to the end
            // of another (indices other than 1 are not on the discs).
            0x48 => {
                let Some(disc) = &self.disc else {
                    return Some(Reply::Check(NOT_READY));
                };
                let toc = &disc.toc;
                let (first, last) = (cdb[4], cdb[7].min(toc.last()));
                let Some(t) = toc.track(first) else {
                    return Some(Reply::Check(BAD_FIELD));
                };
                if last < first {
                    return Some(Reply::Check(BAD_FIELD));
                }
                let (start, end) = (t.start, toc.track_end(last));
                self.play(start, end)
            }
            // PAUSE/RESUME: byte 8 bit 0 resumes.
            0x4B => {
                let resume = cdb[8] & 1 != 0;
                match (self.state, resume) {
                    (Play::Playing | Play::Paused, true) => self.state = Play::Playing,
                    (Play::Playing | Play::Paused, false) => self.state = Play::Paused,
                    _ => return Some(Reply::Check(SEQUENCE)),
                }
                Reply::Done
            }
            // STOP PLAY/SCAN
            0x4E => {
                self.stop();
                Reply::Done
            }
            _ => return None,
        })
    }

    /// Stop playing (STOP PLAY, a stop or an eject of the unit).
    pub fn stop(&mut self) {
        if matches!(self.state, Play::Playing | Play::Paused) {
            self.state = Play::Idle;
        }
    }

    /// READ SUB-CHANNEL's current position (format 1): the track, index,
    /// absolute and relative address.
    fn position(&self, msf: bool) -> Vec<u8> {
        let (adr, track, rel) = match self.disc.as_ref().and_then(|d| d.toc.track_at(self.pos)) {
            Some(t) => (t.adr_control(), t.number, self.pos - t.start),
            None => (0x10, 0, 0),
        };
        let mut d = vec![1, adr, track, 1];
        if msf {
            let [m, s, f] = lba_to_msf(self.pos);
            d.extend_from_slice(&[0, m, s, f]);
            let [m, s, f] = frames_msf(rel);
            d.extend_from_slice(&[0, m, s, f]);
        } else {
            d.extend_from_slice(&self.pos.to_be_bytes());
            d.extend_from_slice(&rel.to_be_bytes());
        }
        d
    }

    /// The disc's left and right sample at the play position.
    fn source(&mut self) -> (i32, i32) {
        let pos = self.pos;
        if self.cache.as_ref().is_none_or(|(at, _)| *at != pos) {
            let mut frame = self
                .cache
                .take()
                .map_or_else(|| Box::new([0u8; FRAME]), |(_, b)| b);
            if let Some(d) = &self.disc {
                d.read_frame(pos, &mut frame);
            }
            self.cache = Some((pos, frame));
        }
        let f = &self.cache.as_ref().expect("read above").1;
        let i = self.sample as usize * 4;
        (
            i32::from(i16::from_le_bytes([f[i], f[i + 1]])),
            i32::from(i16::from_le_bytes([f[i + 2], f[i + 3]])),
        )
    }

    /// On to the disc's next sample; false when the play has ended.
    fn advance(&mut self) -> bool {
        self.sample += 1;
        if self.sample == SAMPLES {
            self.sample = 0;
            self.pos += 1;
            if self.pos >= self.end {
                self.state = Play::Completed;
                return false;
            }
        }
        true
    }

    /// Add what plays during `out` (samples at `rate` Hz, `channels` 1 or
    /// 2 interleaved) to it, and move the play on by as much. Each output
    /// sample is the mean of the disc's samples it covers (or, above the
    /// disc's rate, the one it is in).
    pub fn mix(&mut self, out: &mut [i16], rate: u32, channels: u8) {
        if self.state != Play::Playing || self.disc.is_none() || rate == 0 {
            return;
        }
        let ch = usize::from(channels.clamp(1, 2));
        let rate = u64::from(rate);
        let (vl, vr) = (i32::from(self.volume[0]), i32::from(self.volume[1]));
        for o in out.chunks_exact_mut(ch) {
            // The disc's samples this output sample covers.
            self.phase += RATE;
            let n = self.phase / rate;
            self.phase %= rate;
            let (mut l, mut r) = self.source();
            if n > 1 {
                let (mut sl, mut sr) = (0i32, 0i32);
                let mut taken = 0;
                for _ in 0..n {
                    let (a, b) = self.source();
                    sl += a;
                    sr += b;
                    taken += 1;
                    if !self.advance() {
                        break;
                    }
                }
                l = sl / taken;
                r = sr / taken;
            } else if n == 1 && !self.advance() {
                // (The last sample still sounds.)
            }
            let (l, r) = (l * vl / 255, r * vr / 255);
            if ch == 2 {
                o[0] = o[0].saturating_add(l as i16);
                o[1] = o[1].saturating_add(r as i16);
            } else {
                o[0] = o[0].saturating_add(((l + r) / 2) as i16);
            }
            if self.state != Play::Playing {
                break;
            }
        }
    }
}

/// READ TOC format 1: the first track of the last (the only) session.
fn session_info(toc: &Toc, msf: bool) -> Vec<u8> {
    let t = toc.tracks.first().copied();
    let start = t.map_or(0, |t| t.start);
    let mut d = vec![
        0,
        10,
        1,
        1,
        0,
        t.map_or(0x14, |t| t.adr_control()),
        toc.first(),
        0,
    ];
    if msf {
        let [m, s, f] = lba_to_msf(start);
        d.extend_from_slice(&[0, m, s, f]);
    } else {
        d.extend_from_slice(&start.to_be_bytes());
    }
    d
}

/// READ TOC format 2, the full TOC of the one session: points A0 (first
/// track), A1 (last track), A2 (the lead-out), then each track, 11 bytes
/// each with the position as minutes, seconds and frames.
fn full_toc(toc: &Toc) -> Vec<u8> {
    let mut d = vec![0, 0, 1, 1];
    let control = |audio: bool| if audio { 0x10 } else { 0x14 };
    let first_audio = toc.tracks.first().is_some_and(|t| t.audio);
    let last_audio = toc.tracks.last().is_some_and(|t| t.audio);
    for (point, ctl, pos) in [
        (0xA0, control(first_audio), [toc.first(), 0, 0]),
        (0xA1, control(last_audio), [toc.last(), 0, 0]),
        (0xA2, control(last_audio), lba_to_msf(toc.lead_out)),
    ] {
        d.extend_from_slice(&[1, ctl, 0, point, 0, 0, 0, 0]);
        d.extend_from_slice(&pos);
    }
    for t in &toc.tracks {
        d.extend_from_slice(&[1, t.adr_control(), 0, t.number, 0, 0, 0, 0]);
        d.extend_from_slice(&lba_to_msf(t.start));
    }
    let n = (d.len() - 2) as u16;
    d[..2].copy_from_slice(&n.to_be_bytes());
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::cdda::TocTrack;

    /// A disc of a data track (frames 0-99) and two audio tracks (100-199
    /// and 200-299); each audio frame's samples are its LBA on the left
    /// and minus it on the right.
    fn disc() -> AudioDisc {
        let toc = Toc {
            tracks: vec![
                TocTrack {
                    number: 1,
                    start: 0,
                    audio: false,
                },
                TocTrack {
                    number: 2,
                    start: 100,
                    audio: true,
                },
                TocTrack {
                    number: 3,
                    start: 200,
                    audio: true,
                },
            ],
            lead_out: 300,
        };
        let mut pcm = Vec::new();
        for lba in 100..300i16 {
            for _ in 0..SAMPLES {
                pcm.extend_from_slice(&lba.to_le_bytes());
                pcm.extend_from_slice(&(-lba).to_le_bytes());
            }
        }
        AudioDisc::in_memory(toc, 100, pcm)
    }

    fn player() -> CdPlayer {
        let mut p = CdPlayer::default();
        p.set_disc(Some(disc()));
        p
    }

    fn cmd(p: &mut CdPlayer, bytes: &[u8]) -> Reply {
        p.command(bytes).expect("an audio command")
    }

    /// READ SUB-CHANNEL, current position, MSF or not.
    fn position(p: &mut CdPlayer, msf: bool) -> Vec<u8> {
        let flags = if msf { 2 } else { 0 };
        match cmd(p, &[0x42, flags, 0x40, 1, 0, 0, 0, 0, 16, 0]) {
            Reply::Data(d) => d,
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn the_toc_lists_the_data_and_audio_tracks() {
        let mut p = player();
        let Reply::Data(d) = cmd(&mut p, &[0x43, 0, 0, 0, 0, 0, 0, 0x03, 0x24, 0]) else {
            panic!()
        };
        assert_eq!(&d[..4], &[0, 34, 1, 3]);
        assert_eq!(d[5], 0x14, "track 1 is data");
        assert_eq!((d[13], d[14]), (0x10, 2), "track 2 is audio");
        assert_eq!(&d[16..20], &100u32.to_be_bytes());
        assert_eq!(d[30], 0xAA);
        assert_eq!(&d[32..36], &300u32.to_be_bytes(), "the lead-out");
        // The allocation length cuts it.
        let Reply::Data(d) = cmd(&mut p, &[0x43, 0, 0, 0, 0, 0, 0, 0, 4, 0]) else {
            panic!()
        };
        assert_eq!(d.len(), 4);
        // Full TOC: A0, A1, A2 and three tracks.
        let Reply::Data(d) = cmd(&mut p, &[0x43, 0, 2, 0, 0, 0, 0, 1, 0, 0]) else {
            panic!()
        };
        assert_eq!(d.len(), 4 + 6 * 11);
        // Without an audio disc READ TOC is the drive's own.
        let mut empty = CdPlayer::default();
        assert_eq!(empty.command(&[0x43, 0, 0, 0, 0, 0, 0, 0, 12, 0]), None);
    }

    #[test]
    fn play_msf_plays_to_its_end_and_reports_where_it_is() {
        let mut p = player();
        // From track 2's start (MSF of LBA 100) to LBA 102.
        let [m, s, f] = lba_to_msf(100);
        let [m2, s2, f2] = lba_to_msf(102);
        assert_eq!(
            cmd(&mut p, &[0x47, 0, 0, m, s, f, m2, s2, f2, 0]),
            Reply::Done
        );
        let d = position(&mut p, false);
        assert_eq!(&d[..4], &[0, 0x11, 0, 12], "playing, 12 bytes of position");
        assert_eq!(&d[4..8], &[1, 0x10, 2, 1], "track 2, index 1");
        assert_eq!(&d[8..12], &100u32.to_be_bytes());
        assert_eq!(&d[12..16], &0u32.to_be_bytes());
        // One frame at the disc's rate: on to LBA 101.
        let mut out = vec![0i16; 2 * SAMPLES as usize];
        p.mix(&mut out, 44_100, 2);
        assert_eq!((out[0], out[1]), (100, -100));
        assert_eq!(p.pos, 101);
        let d = position(&mut p, true);
        assert_eq!(&d[8..12], &[0, m, s, f + 1], "absolute MSF");
        assert_eq!(&d[12..16], &[0, 0, 0, 1], "relative MSF: one frame in");
        // The second frame ends the play; completion is reported once.
        let mut out = vec![0i16; 4 * SAMPLES as usize];
        p.mix(&mut out, 44_100, 2);
        assert_eq!(out[2 * SAMPLES as usize - 2], 101);
        assert_eq!(out[2 * SAMPLES as usize], 0, "silence after the end");
        assert_eq!(position(&mut p, false)[1], 0x13);
        assert_eq!(position(&mut p, false)[1], 0x15);
    }

    #[test]
    fn play_track_index_and_play_audio_cover_whole_tracks_and_lengths() {
        let mut p = player();
        assert_eq!(cmd(&mut p, &[0x48, 0, 0, 0, 3, 1, 0, 3, 1, 0]), Reply::Done);
        assert_eq!((p.pos, p.end), (200, 300));
        // To a track past the last: the last.
        assert_eq!(cmd(&mut p, &[0x48, 0, 0, 0, 2, 1, 0, 9, 1, 0]), Reply::Done);
        assert_eq!((p.pos, p.end), (100, 300));
        assert_eq!(
            cmd(&mut p, &[0x48, 0, 0, 0, 7, 1, 0, 9, 1, 0]),
            Reply::Check(BAD_FIELD)
        );
        // PLAY AUDIO (10): LBA 150, 20 frames; (12): LBA 250, 10 frames.
        assert_eq!(
            cmd(&mut p, &[0x45, 0, 0, 0, 0, 150, 0, 0, 20, 0]),
            Reply::Done
        );
        assert_eq!((p.pos, p.end), (150, 170));
        let c12 = [0xA5, 0, 0, 0, 0, 250, 0, 0, 0, 10, 0, 0];
        assert_eq!(cmd(&mut p, &c12), Reply::Done);
        assert_eq!((p.pos, p.end), (250, 260));
        // A length of 0 plays nothing.
        assert_eq!(
            cmd(&mut p, &[0x45, 0, 0, 0, 0, 150, 0, 0, 0, 0]),
            Reply::Done
        );
        assert_eq!((p.pos, p.end), (250, 260));
    }

    #[test]
    fn the_data_track_and_the_lead_out_are_refused() {
        let mut p = player();
        assert_eq!(
            cmd(&mut p, &[0x45, 0, 0, 0, 0, 10, 0, 0, 5, 0]),
            Reply::Check(NOT_AUDIO)
        );
        assert_eq!(
            cmd(&mut p, &[0x45, 0, 0, 0, 1, 40, 0, 0, 5, 0]),
            Reply::Check(LBA_RANGE),
            "past the lead-out"
        );
        let [m, s, f] = lba_to_msf(150);
        let [m2, s2, f2] = lba_to_msf(120);
        assert_eq!(
            cmd(&mut p, &[0x47, 0, 0, m, s, f, m2, s2, f2, 0]),
            Reply::Check(BAD_FIELD),
            "the end before the start"
        );
        let mut empty = CdPlayer::default();
        assert_eq!(
            cmd(&mut empty, &[0x45, 0, 0, 0, 0, 150, 0, 0, 20, 0]),
            Reply::Check(NOT_READY)
        );
    }

    #[test]
    fn pause_resume_and_stop() {
        let mut p = player();
        assert_eq!(
            cmd(&mut p, &[0x4B, 0, 0, 0, 0, 0, 0, 0, 1, 0]),
            Reply::Check(SEQUENCE)
        );
        cmd(&mut p, &[0x48, 0, 0, 0, 2, 1, 0, 2, 1, 0]);
        assert_eq!(cmd(&mut p, &[0x4B, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Reply::Done);
        assert_eq!(position(&mut p, false)[1], 0x12, "paused");
        let mut out = vec![0i16; 1000];
        p.mix(&mut out, 22_050, 1);
        assert!(
            out.iter().all(|&s| s == 0) && p.pos == 100,
            "a pause stands still"
        );
        cmd(&mut p, &[0x4B, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(position(&mut p, false)[1], 0x11);
        cmd(&mut p, &[0x4E, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(position(&mut p, false)[1], 0x15, "stopped: no status");
        assert!(!p.playing());
    }

    /// At half the disc's rate in mono, each output sample is the mean of
    /// two of the disc's, both channels together, at the port volumes.
    #[test]
    fn mixing_resamples_to_the_machines_rate_and_volume() {
        let mut p = player();
        cmd(&mut p, &[0x48, 0, 0, 0, 2, 1, 0, 3, 1, 0]);
        let mut out = vec![1000i16; 294];
        p.mix(&mut out, 22_050, 1);
        // (100 + -100) / 2 = 0 added to 1000.
        assert!(out.iter().all(|&s| s == 1000));
        assert_eq!(p.pos, 101, "294 output samples are one frame");
        p.set_audio_page(&[4, 0, 0, 0, 0, 75, 1, 128, 2, 0]);
        let mut out = vec![0i16; 2];
        p.mix(&mut out, 44_100, 2);
        assert_eq!((out[0], out[1]), (101 * 128 / 255, 0));
        assert_eq!(&p.audio_page()[8..12], &[1, 128, 2, 0]);
        // A disc without audio tracks plays nothing.
        let mut q = CdPlayer::default();
        q.set_disc(Some(AudioDisc::in_memory(Toc::data_only(10), 0, vec![])));
        assert!(!q.has_disc());
    }
}
