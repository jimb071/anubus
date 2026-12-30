//! Screenshots and video of the Mac's picture (F12 > Capture).
//!
//! A screenshot is the picture as the Mac draws it, at its own size, as a
//! PNG. A recording is an MP4 of that picture, one frame for every
//! [`RECORD_EVERY`] emulated frames, encoded on a thread of its own:
//!
//! - with `ffmpeg` on the `PATH` (or named by `MAC_FFMPEG`), by ffmpeg, with
//!   the Mac's sound;
//! - otherwise by the encoder built into the app (OpenH264), without sound
//!   (there is no AAC encoder to go with it).
//!
//! The video's clock is the Mac's: every emulated frame is a sixtieth of a
//! second of video, whatever speed the emulator ran at while recording.

use super::*;
use std::io::Write;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};

/// One frame of video for this many emulated frames (30 a second).
pub(crate) const RECORD_EVERY: u32 = 2;
/// The video's time scale: ticks a second such that an emulated frame
/// (16.625 ms, 60.15 Hz) is `FRAME_TICKS` of them.
pub(crate) const TIMESCALE: u32 = 6015;
const FRAME_TICKS: u32 = 100;
/// Frames waiting for the encoder before new ones are dropped (the frame
/// before them is then shown longer).
const QUEUE: usize = 8;

/// Where screenshots and recordings go unless the dialog says otherwise.
pub(crate) fn captures_dir() -> PathBuf {
    config::repo_root().join("captures")
}

/// The Mac's picture as `0x00RRGGBB` words.
pub(crate) struct Picture {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) xrgb: Vec<u32>,
}

/// CRC-32 (PNG's).
fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// `picture` as a PNG (8-bit RGB, compressed).
pub(crate) fn png(picture: &Picture) -> Vec<u8> {
    let (w, h) = (picture.w as usize, picture.h as usize);
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for row in picture.xrgb.chunks(w.max(1)).take(h) {
        raw.push(0); // filter: none
        for p in row {
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&picture.w.to_be_bytes());
    ihdr.extend_from_slice(&picture.h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// `src` (`sw` x `sh`) scaled to fit `w` x `h` and centred on black: the
/// Mac changed its screen mode while a recording of another size runs.
pub(crate) fn fit(src: &[u32], (sw, sh): (u32, u32), (w, h): (u32, u32)) -> Vec<u32> {
    if (sw, sh) == (w, h) {
        return src.to_vec();
    }
    let mut out = vec![0u32; (w * h) as usize];
    if sw == 0 || sh == 0 {
        return out;
    }
    let f = (f64::from(w) / f64::from(sw)).min(f64::from(h) / f64::from(sh));
    let dw = ((f64::from(sw) * f) as u32).clamp(1, w);
    let dh = ((f64::from(sh) * f) as u32).clamp(1, h);
    let (ox, oy) = ((w - dw) / 2, (h - dh) / 2);
    for y in 0..dh {
        let row = &src[((y * sh / dh) * sw) as usize..];
        let dst = ((oy + y) * w + ox) as usize;
        for x in 0..dw {
            out[dst + x as usize] = row[(x * sw / dw) as usize];
        }
    }
    out
}

/// The ffmpeg to use: `MAC_FFMPEG`, else `ffmpeg` on the `PATH`; `None`
/// when it does not run.
pub(crate) fn find_ffmpeg() -> Option<PathBuf> {
    let exe = std::env::var_os("MAC_FFMPEG")
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from("ffmpeg"), PathBuf::from);
    let mut c = std::process::Command::new(&exe);
    c.arg("-version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    quiet(&mut c);
    c.status().ok().filter(|s| s.success()).map(|_| exe)
}

/// What a recording started now would use (looked up once: the menu shows
/// it every frame).
pub(crate) fn record_note() -> &'static str {
    static NOTE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    NOTE.get_or_init(|| {
        if find_ffmpeg().is_some() {
            "ffmpeg found: H.264 video with the Mac's sound"
        } else {
            "ffmpeg not found: built-in H.264 encoder, no sound"
        }
    })
}

/// No console window for a child process (Windows).
fn quiet(c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// ffmpeg's arguments to encode raw frames from its standard input
/// (`0x00RRGGBB` words in memory order: B, G, R, unused) to `out`.
pub(crate) fn ffmpeg_video_args((w, h): (u32, u32), out: &Path) -> Vec<String> {
    let rate = format!("{TIMESCALE}/{}", FRAME_TICKS * RECORD_EVERY);
    [
        "-y",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgr0",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &rate,
        "-i",
        "pipe:0",
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "18",
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
    ]
    .into_iter()
    .map(String::from)
    .chain([out.to_string_lossy().into_owned()])
    .collect()
}

/// ffmpeg's arguments to put the sound in `wav` beside the video in
/// `video`, as `out`.
pub(crate) fn ffmpeg_mux_args(video: &Path, wav: &Path, out: &Path) -> Vec<String> {
    let s = |p: &Path| p.to_string_lossy().into_owned();
    vec![
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        s(video),
        "-i".into(),
        s(wav),
        "-c:v".into(),
        "copy".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "160k".into(),
        "-movflags".into(),
        "+faststart".into(),
        s(out),
    ]
}

/// What the recorder sends its encoder.
enum Msg {
    /// A picture, after `gaps` frame times in which the one before it stays
    /// (the queue was full, or the emulator ran several frames at once).
    Frame {
        px: Vec<u32>,
        size: (u32, u32),
        gaps: u32,
    },
    Audio {
        pcm: Vec<i16>,
        rate: u32,
        channels: u8,
    },
    /// The recording ends after this many more frame times of the last
    /// picture (pictures left out at the very end).
    Gaps(u32),
}

/// What a finished recording was.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) frames: u64,
    pub(crate) sound: bool,
}

/// Where the frames go.
trait Sink {
    /// The next picture (already the recording's size), `gaps` frame times
    /// after the last one ended.
    fn frame(&mut self, px: &[u32], gaps: u32) -> Result<(), String>;
    fn audio(&mut self, pcm: &[i16], rate: u32, channels: u8) -> Result<(), String>;
    /// The last picture stays for `gaps` more frame times.
    fn gaps(&mut self, gaps: u32) -> Result<(), String>;
    fn finish(self: Box<Self>) -> Result<Report, String>;
}

/// The encoder built into the app: OpenH264 into an MP4, video only.
struct H264Sink {
    encoder: openh264::encoder::Encoder,
    size: (u32, u32),
    path: PathBuf,
    writer: Option<mp4::Mp4Writer<std::io::BufWriter<std::fs::File>>>,
    /// The sample not written yet (its duration grows with the gaps after
    /// it): bytes, key frame, duration in ticks.
    held: Option<(Vec<u8>, bool, u32)>,
    time: u64,
    frames: u64,
    rgb: Vec<u8>,
}

/// The NAL units of an Annex B byte stream (without their start codes).
pub(crate) fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &(_, from)) in starts.iter().enumerate() {
        let mut to = starts.get(k + 1).map_or(stream.len(), |n| n.0);
        // (A four-byte start code's first zero belongs to it.)
        while to > from && stream[to - 1] == 0 && k + 1 < starts.len() {
            to -= 1;
        }
        if to > from {
            out.push(&stream[from..to]);
        }
    }
    out
}

impl H264Sink {
    fn start(path: &Path, size: (u32, u32)) -> Result<H264Sink, String> {
        use openh264::encoder::{BitRate, EncoderConfig, FrameRate};
        let fps = TIMESCALE as f32 / (FRAME_TICKS * RECORD_EVERY) as f32;
        // About 0.2 bits a pixel a frame, and never under 2 Mbit/s.
        let bps = (u64::from(size.0) * u64::from(size.1) * 6).clamp(2_000_000, 20_000_000);
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(bps as u32))
            .max_frame_rate(FrameRate::from_hz(fps))
            .skip_frames(false);
        let encoder = openh264::encoder::Encoder::with_api_config(
            openh264::OpenH264API::from_source(),
            config,
        )
        .map_err(|e| format!("the H.264 encoder did not start: {e}"))?;
        // (Fail now, not at the first frame, if the file cannot be made.)
        std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(H264Sink {
            encoder,
            size,
            path: path.to_path_buf(),
            writer: None,
            held: None,
            time: 0,
            frames: 0,
            rgb: Vec::new(),
        })
    }

    /// Write the held sample, if any.
    fn flush(&mut self) -> Result<(), String> {
        let (Some((bytes, key, duration)), Some(w)) = (self.held.take(), self.writer.as_mut())
        else {
            return Ok(());
        };
        w.write_sample(
            1,
            &mp4::Mp4Sample {
                start_time: self.time,
                duration,
                rendering_offset: 0,
                is_sync: key,
                bytes: bytes.into(),
            },
        )
        .map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.time += u64::from(duration);
        Ok(())
    }
}

impl Sink for H264Sink {
    fn frame(&mut self, px: &[u32], gaps: u32) -> Result<(), String> {
        let ticks = FRAME_TICKS * RECORD_EVERY;
        if let Some(h) = &mut self.held {
            h.2 += gaps * ticks;
        }
        self.rgb.clear();
        for p in px {
            self.rgb
                .extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let yuv = openh264::formats::YUVBuffer::from_rgb8_source(
            openh264::formats::RgbSliceU8::new(&self.rgb, (w, h)),
        );
        let stream = self
            .encoder
            .encode(&yuv)
            .map_err(|e| format!("the H.264 encoder failed: {e}"))?
            .to_vec();
        let (mut sps, mut pps, mut key) = (None, None, false);
        let mut sample = Vec::with_capacity(stream.len());
        for nal in nal_units(&stream) {
            match nal[0] & 0x1F {
                7 => sps = Some(nal.to_vec()),
                8 => pps = Some(nal.to_vec()),
                kind => {
                    key |= kind == 5;
                    sample.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                    sample.extend_from_slice(nal);
                }
            }
        }
        if self.writer.is_none() {
            // The first frame carries the parameter sets the file's header
            // needs.
            let (Some(sps), Some(pps)) = (sps, pps) else {
                return Err("the H.264 encoder gave no parameter sets".into());
            };
            let brand = |s: &str| s.parse::<mp4::FourCC>().expect("four characters");
            let file = std::fs::File::create(&self.path)
                .map_err(|e| format!("{}: {e}", self.path.display()))?;
            let mut writer = mp4::Mp4Writer::write_start(
                std::io::BufWriter::new(file),
                &mp4::Mp4Config {
                    major_brand: brand("isom"),
                    minor_version: 512,
                    compatible_brands: vec![
                        brand("isom"),
                        brand("iso2"),
                        brand("avc1"),
                        brand("mp41"),
                    ],
                    timescale: TIMESCALE,
                },
            )
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
            writer
                .add_track(&mp4::TrackConfig {
                    track_type: mp4::TrackType::Video,
                    timescale: TIMESCALE,
                    language: "und".into(),
                    media_conf: mp4::MediaConfig::AvcConfig(mp4::AvcConfig {
                        width: self.size.0 as u16,
                        height: self.size.1 as u16,
                        seq_param_set: sps,
                        pic_param_set: pps,
                    }),
                })
                .map_err(|e| format!("{}: {e}", self.path.display()))?;
            self.writer = Some(writer);
        }
        if sample.is_empty() {
            // The encoder skipped the frame: the one before stays.
            if let Some(h) = &mut self.held {
                h.2 += ticks;
            }
            return Ok(());
        }
        self.flush()?;
        self.held = Some((sample, key, ticks));
        self.frames += 1;
        Ok(())
    }

    fn audio(&mut self, _: &[i16], _: u32, _: u8) -> Result<(), String> {
        Ok(())
    }

    fn gaps(&mut self, gaps: u32) -> Result<(), String> {
        if let Some(h) = &mut self.held {
            h.2 += gaps * FRAME_TICKS * RECORD_EVERY;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Report, String> {
        self.flush()?;
        match self.writer.as_mut() {
            Some(w) => w
                .write_end()
                .map_err(|e| format!("{}: {e}", self.path.display()))?,
            None => {
                // Nothing was recorded: no empty file left behind.
                let _ = std::fs::remove_file(&self.path);
                return Err("no frame was recorded".into());
            }
        }
        if let Some(w) = self.writer.take() {
            w.into_writer()
                .flush()
                .map_err(|e| format!("{}: {e}", self.path.display()))?;
        }
        Ok(Report {
            frames: self.frames,
            sound: false,
        })
    }
}

/// ffmpeg: frames down its standard input, the sound into a WAV file
/// beside the output, the two put together when the recording ends.
struct FfmpegSink {
    exe: PathBuf,
    child: std::process::Child,
    path: PathBuf,
    video: PathBuf,
    wav: PathBuf,
    /// The WAV file, its rate and channels, and bytes of samples so far.
    sound: Option<(std::io::BufWriter<std::fs::File>, u32, u8, u64)>,
    last: Vec<u8>,
    frames: u64,
}

/// A WAV header for 16-bit samples (`bytes` of them).
pub(crate) fn wav_header(rate: u32, channels: u8, bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let align = u16::from(channels) * 2;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + bytes).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&u16::from(channels).to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * u32::from(align)).to_le_bytes());
    h[32..34].copy_from_slice(&align.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&bytes.to_le_bytes());
    h
}

/// `path` with `tag` before its extension (a working file beside it).
fn beside(path: &Path, tag: &str, ext: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map_or_else(|| "recording".into(), |s| s.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}.{tag}.{ext}"))
}

impl FfmpegSink {
    fn start(exe: &Path, path: &Path, size: (u32, u32)) -> Result<FfmpegSink, String> {
        let video = beside(path, "video", "mp4");
        let mut c = std::process::Command::new(exe);
        c.args(ffmpeg_video_args(size, &video))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        quiet(&mut c);
        let child = c
            .spawn()
            .map_err(|e| format!("ffmpeg did not start: {e}"))?;
        Ok(FfmpegSink {
            exe: exe.to_path_buf(),
            child,
            path: path.to_path_buf(),
            video,
            wav: beside(path, "sound", "wav"),
            sound: None,
            last: Vec::new(),
            frames: 0,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.child
            .stdin
            .as_mut()
            .ok_or("ffmpeg's input is closed")?
            .write_all(bytes)
            .map_err(|e| format!("ffmpeg stopped taking frames: {e}"))
    }
}

impl Sink for FfmpegSink {
    fn gaps(&mut self, gaps: u32) -> Result<(), String> {
        if self.last.is_empty() {
            return Ok(());
        }
        let last = std::mem::take(&mut self.last);
        let r = (0..gaps).try_for_each(|_| self.write(&last));
        self.last = last;
        r
    }

    fn frame(&mut self, px: &[u32], gaps: u32) -> Result<(), String> {
        self.gaps(gaps)?;
        self.last.clear();
        self.last.extend_from_slice(bytemuck::cast_slice(px));
        let last = std::mem::take(&mut self.last);
        let r = self.write(&last);
        self.last = last;
        self.frames += 1;
        r
    }

    fn audio(&mut self, pcm: &[i16], rate: u32, channels: u8) -> Result<(), String> {
        if pcm.is_empty() || rate == 0 || channels == 0 {
            return Ok(());
        }
        if self.sound.is_none() {
            let mut f = std::io::BufWriter::new(
                std::fs::File::create(&self.wav)
                    .map_err(|e| format!("{}: {e}", self.wav.display()))?,
            );
            f.write_all(&wav_header(rate, channels, 0))
                .map_err(|e| e.to_string())?;
            self.sound = Some((f, rate, channels, 0));
        }
        let Some((f, r, c, n)) = &mut self.sound else {
            return Ok(());
        };
        if (*r, *c) != (rate, channels) {
            // The Mac changed its sound format: what follows would play at
            // the wrong speed, so it is left out.
            return Ok(());
        }
        f.write_all(bytemuck::cast_slice(pcm))
            .map_err(|e| e.to_string())?;
        *n += pcm.len() as u64 * 2;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Report, String> {
        use std::io::{Seek, SeekFrom};
        drop(self.child.stdin.take());
        let status = self.child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
        let mut sound = false;
        if let Some((mut f, rate, channels, bytes)) = self.sound.take() {
            let patched = f
                .seek(SeekFrom::Start(0))
                .and_then(|_| {
                    f.write_all(&wav_header(
                        rate,
                        channels,
                        bytes.min(u64::from(u32::MAX - 36)) as u32,
                    ))
                })
                .and_then(|()| f.flush());
            drop(f);
            sound = patched.is_ok() && bytes > 0;
        }
        if !status.success() {
            let _ = std::fs::remove_file(&self.video);
            let _ = std::fs::remove_file(&self.wav);
            return Err(format!("ffmpeg ended with {status}"));
        }
        if sound {
            let mut c = std::process::Command::new(&self.exe);
            c.args(ffmpeg_mux_args(&self.video, &self.wav, &self.path))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            quiet(&mut c);
            sound = c.status().is_ok_and(|s| s.success());
        }
        if sound {
            let _ = std::fs::remove_file(&self.video);
        } else {
            // No sound, or it could not be added: the video alone.
            let _ = std::fs::remove_file(&self.path);
            std::fs::rename(&self.video, &self.path)
                .map_err(|e| format!("{}: {e}", self.path.display()))?;
        }
        let _ = std::fs::remove_file(&self.wav);
        Ok(Report {
            frames: self.frames,
            sound,
        })
    }
}

/// Which encoder a recording uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    Ffmpeg(PathBuf),
    BuiltIn,
}

/// The encoder's thread: everything the recorder sends, then the file is
/// finished.
fn encode(rx: &Receiver<Msg>, mut sink: Box<dyn Sink>, size: (u32, u32)) -> Result<Report, String> {
    for msg in rx {
        match msg {
            Msg::Frame {
                px,
                size: from,
                gaps,
            } => sink.frame(&fit(&px, from, size), gaps)?,
            Msg::Audio {
                pcm,
                rate,
                channels,
            } => sink.audio(&pcm, rate, channels)?,
            Msg::Gaps(n) => sink.gaps(n)?,
        }
    }
    sink.finish()
}

/// A recording under way.
pub(crate) struct Recorder {
    tx: Option<SyncSender<Msg>>,
    worker: Option<std::thread::JoinHandle<Result<Report, String>>>,
    pub(crate) path: PathBuf,
    backend: Backend,
    /// Emulated frames since the start, and frame times of video sent or
    /// left as gaps.
    ticks: u64,
    slots: u64,
    /// Frame times since the last picture that got through.
    gaps: u32,
    pub(crate) dropped: u64,
}

impl Recorder {
    /// Start recording pictures of `size` (made even, as H.264 wants) to
    /// `path`.
    pub(crate) fn start(
        path: &Path,
        size: (u32, u32),
        backend: Backend,
    ) -> Result<Recorder, String> {
        let size = ((size.0.max(2) + 1) & !1, (size.1.max(2) + 1) & !1);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let sink: Box<dyn Sink + Send> = match &backend {
            Backend::Ffmpeg(exe) => Box::new(FfmpegSink::start(exe, path, size)?),
            Backend::BuiltIn => Box::new(H264Sink::start(path, size)?),
        };
        let (tx, rx) = sync_channel(QUEUE);
        let worker = std::thread::Builder::new()
            .name("video encoder".into())
            .spawn(move || encode(&rx, sink, size))
            .map_err(|e| format!("the encoder's thread did not start: {e}"))?;
        Ok(Recorder {
            tx: Some(tx),
            worker: Some(worker),
            path: path.to_path_buf(),
            backend,
            ticks: 0,
            slots: 0,
            gaps: 0,
            dropped: 0,
        })
    }

    /// The emulator ran `frames` frames and the picture is now `picture`
    /// (asked for only when a frame of video is due). False when the
    /// encoder has stopped (the recording is over; `finish` says why).
    pub(crate) fn frames(&mut self, frames: u32, picture: impl FnOnce() -> Picture) -> bool {
        self.ticks += u64::from(frames);
        let due = self.ticks / u64::from(RECORD_EVERY) - self.slots;
        if due == 0 {
            return true;
        }
        self.slots += due;
        // (All but the last of the frame times due had no picture.)
        self.gaps += (due - 1) as u32;
        let Some(tx) = &self.tx else { return false };
        let p = picture();
        match tx.try_send(Msg::Frame {
            px: p.xrgb,
            size: (p.w, p.h),
            gaps: self.gaps,
        }) {
            Ok(()) => {
                self.gaps = 0;
                true
            }
            Err(TrySendError::Full(_)) => {
                // The encoder is behind: this picture is left out and the
                // one before it stays on.
                self.gaps += 1;
                self.dropped += 1;
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Sound the Mac made (kept in step with the frames by the encoder).
    pub(crate) fn audio(&mut self, pcm: &[i16], rate: u32, channels: u8) {
        if pcm.is_empty() || self.backend == Backend::BuiltIn {
            return;
        }
        if let Some(tx) = &self.tx {
            // (Sound is small: it waits for room instead of being dropped.)
            let _ = tx.send(Msg::Audio {
                pcm: pcm.to_vec(),
                rate,
                channels,
            });
        }
    }

    /// What the menu says while recording.
    pub(crate) fn status(&self) -> String {
        let secs = self.ticks * u64::from(FRAME_TICKS) / u64::from(TIMESCALE);
        let how = match self.backend {
            Backend::Ffmpeg(_) => "ffmpeg, with sound",
            Backend::BuiltIn => "built-in encoder, no sound",
        };
        format!("REC {:02}:{:02} ({how})", secs / 60, secs % 60)
    }

    /// End the recording and finish the file.
    pub(crate) fn finish(mut self) -> Result<Report, String> {
        self.close()
    }

    fn close(&mut self) -> Result<Report, String> {
        if let Some(tx) = self.tx.take() {
            if self.gaps > 0 {
                let _ = tx.send(Msg::Gaps(self.gaps));
            }
        }
        match self.worker.take() {
            Some(w) => w
                .join()
                .unwrap_or_else(|_| Err("the encoder's thread failed".into())),
            None => Err("the recording was already finished".into()),
        }
    }
}

impl Drop for Recorder {
    /// A recording dropped without `finish` (the app quits) still gets a
    /// complete file.
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.close();
        }
    }
}

/// Captures asked for in the environment, for scripts and checks (no
/// dialogs): `MAC_RECORD=file.mp4` records from the first emulated frame,
/// `MAC_SCREENSHOT=file.png` saves the picture, both when
/// `MAC_CAPTURE_FRAMES` emulated frames (default 600, ten seconds) have run;
/// the recording ends there too.
pub(crate) struct Scripted {
    record: Option<PathBuf>,
    shot: Option<PathBuf>,
    after: u64,
    seen: u64,
}

impl Scripted {
    pub(crate) fn from_env() -> Option<Scripted> {
        let path = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let (record, shot) = (path("MAC_RECORD"), path("MAC_SCREENSHOT"));
        (record.is_some() || shot.is_some()).then(|| Scripted {
            record,
            shot,
            after: std::env::var("MAC_CAPTURE_FRAMES")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(600),
            seen: 0,
        })
    }
}

impl App {
    /// The environment's captures (see [`Scripted`]), as frames go by.
    fn scripted(&mut self, frames: u32) {
        let Some(mut s) = self.scripted.take() else {
            return;
        };
        if s.seen == 0 {
            if let Some(path) = &s.record {
                let backend = find_ffmpeg().map_or(Backend::BuiltIn, Backend::Ffmpeg);
                let p = self.picture();
                match Recorder::start(path, (p.w, p.h), backend) {
                    Ok(r) => {
                        eprintln!("capture: {} to {}", r.status(), path.display());
                        self.recorder = Some(r);
                    }
                    Err(e) => eprintln!("capture: cannot record: {e}"),
                }
            }
        }
        s.seen += u64::from(frames);
        if s.seen < s.after {
            self.scripted = Some(s);
            return;
        }
        if let Some(path) = &s.shot {
            match std::fs::write(path, png(&self.picture())) {
                Ok(()) => eprintln!("capture: screenshot saved to {}", path.display()),
                Err(e) => eprintln!("capture: cannot save {}: {e}", path.display()),
            }
        }
        if let Some(r) = self.recorder.take().filter(|_| s.record.is_some()) {
            let (path, dropped) = (r.path.clone(), r.dropped);
            match r.finish() {
                Ok(rep) => eprintln!(
                    "capture: video saved to {} ({} frames, {} left out, sound: {})",
                    path.display(),
                    rep.frames,
                    dropped,
                    rep.sound
                ),
                Err(e) => eprintln!("capture: the recording failed: {e}"),
            }
            self.update_title();
        }
    }

    /// The Mac's picture now, as the window shows it before scaling.
    pub(crate) fn picture(&self) -> Picture {
        let fb = self.mac.framebuffer();
        let mut xrgb = Vec::new();
        if let Some(cf) = self.mac.color_frame() {
            cf.to_xrgb(&mut xrgb);
            return Picture {
                w: cf.width,
                h: cf.height,
                xrgb,
            };
        }
        xrgb.reserve((fb.width * fb.height) as usize);
        for y in 0..fb.height {
            let row = &fb.data[(y * fb.stride) as usize..];
            if fb.format == PixelFormat::Xrgb8888 {
                xrgb.extend(
                    row.as_chunks::<4>()
                        .0
                        .iter()
                        .take(fb.width as usize)
                        .map(|p| u32::from_le_bytes(*p) & 0x00FF_FFFF),
                );
            } else {
                xrgb.extend((0..fb.width).map(|x| {
                    if (row[(x / 8) as usize] >> (7 - x % 8)) & 1 != 0 {
                        BLACK
                    } else {
                        WHITE
                    }
                }));
            }
        }
        Picture {
            w: fb.width,
            h: fb.height,
            xrgb,
        }
    }

    /// A save dialog in the captures folder with a dated name.
    fn capture_dialog(&self, title: &str, ext: &str, kind: &str) -> Option<PathBuf> {
        let dir = captures_dir();
        let _ = std::fs::create_dir_all(&dir);
        self.free_pointer_for_dialog();
        let name = format!(
            "{}-{}.{ext}",
            self.profile.model,
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let mut d = rfd::FileDialog::new()
            .set_title(title)
            .set_directory(crate::menu::native_dir(&dir))
            .set_file_name(name)
            .add_filter(kind, &[ext]);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        d.save_file()
            .map(|p| config::with_default_extension(p, ext))
    }

    /// Capture > Save Screenshot to File...: the picture as it is when the
    /// item is chosen (the F12 window is not part of it).
    pub(crate) fn save_screenshot(&mut self) {
        let picture = self.picture();
        let Some(path) = self.capture_dialog("Save Screenshot", "png", "PNG image") else {
            return;
        };
        match std::fs::write(&path, png(&picture)) {
            Ok(()) => self.show_toast(format!("Screenshot saved: {}", path.display())),
            Err(e) => self.notice(
                MessageLevel::Error,
                &format!("Cannot save {}: {e}", path.display()),
            ),
        }
    }

    /// Capture > Record Video to File... / Stop Recording.
    pub(crate) fn toggle_recording(&mut self) {
        if self.recorder.is_some() {
            self.stop_recording();
            return;
        }
        let Some(path) = self.capture_dialog("Record Video", "mp4", "MP4 video") else {
            return;
        };
        let backend = find_ffmpeg().map_or(Backend::BuiltIn, Backend::Ffmpeg);
        let p = self.picture();
        match Recorder::start(&path, (p.w, p.h), backend) {
            Ok(r) => {
                self.show_toast(format!("{}: {}", r.status(), path.display()));
                self.recorder = Some(r);
            }
            Err(e) => self.notice(MessageLevel::Error, &format!("Cannot record: {e}")),
        }
        self.update_title();
    }

    /// Finish the recording, if one runs, and say what became of it.
    pub(crate) fn stop_recording(&mut self) {
        let Some(r) = self.recorder.take() else {
            return;
        };
        let (path, dropped) = (r.path.clone(), r.dropped);
        match r.finish() {
            Ok(report) => {
                let sound = if report.sound {
                    "with sound"
                } else {
                    "no sound"
                };
                let late = if dropped > 0 {
                    format!(", {dropped} frames left out (the encoder was behind)")
                } else {
                    String::new()
                };
                self.show_toast(format!(
                    "Video saved: {} ({} frames, {sound}{late})",
                    path.display(),
                    report.frames
                ));
            }
            Err(e) => self.notice(
                MessageLevel::Error,
                &format!("The recording {} failed: {e}", path.display()),
            ),
        }
        self.update_title();
    }

    /// After the emulator ran `frames` frames: the recording's next picture
    /// when one is due.
    pub(crate) fn record_frames(&mut self, frames: u32) {
        self.scripted(frames);
        let Some(mut r) = self.recorder.take() else {
            return;
        };
        if r.frames(frames, || self.picture()) {
            self.recorder = Some(r);
        } else {
            // The encoder stopped by itself: say why.
            self.recorder = Some(r);
            self.stop_recording();
        }
    }

    /// The sound of the frames just run, for the recording.
    pub(crate) fn record_audio(&mut self) {
        if let Some(r) = &mut self.recorder {
            r.audio(
                &self.pcm,
                self.mac.audio_sample_rate(),
                self.mac.audio_channels(),
            );
        }
    }

    /// Capture > Open Captures Folder.
    pub(crate) fn open_captures(&self) {
        let dir = captures_dir();
        let _ = std::fs::create_dir_all(&dir);
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(opener).arg(&dir).spawn() {
            self.notice(
                MessageLevel::Info,
                &format!("Captures are saved in {} ({e})", dir.display()),
            );
        }
    }
}
