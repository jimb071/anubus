//! cpal audio output: resamples the machine's stream (22,254.5 Hz mono for
//! the 68k Macs, 44,100 Hz stereo for the Power Macintosh G3) to the device
//! rate with linear interpolation, through a small shared queue.
//!
//! The emulator produces sound a video frame at a time, paced by the host's
//! timer; the device takes it at its own clock. The queue between the two
//! ([`Stream`]) starts playing once it holds [`PREBUFFER_SECONDS`] of sound,
//! so a frame that arrives a few milliseconds late does not run it dry, and
//! it nudges the playback rate by at most [`MAX_RATE_TRIM`] to stay near
//! that fill, so the two clocks drifting apart neither empties nor
//! overflows it. A larger surplus (the emulator running ahead of real
//! time) is read up to [`MAX_SURPLUS_TRIM`] faster still, and what even
//! that cannot take is skipped in one piece, blended in over
//! [`BLEND_FRAMES`], so the queue goes back to its fill and stays there
//! once the emulator keeps real time again.
//!
//! A queue that runs dry again soon after it started playing (the
//! emulator's frames arriving unevenly, as when a game is short of
//! processor) keeps [`FILL_STEP`] more in reserve each time, up to
//! [`MAX_FILL_SECONDS`]; after [`EASE_SECONDS`] of playing without running
//! dry it gives back a step.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Keep at most ~150 ms queued so a stall doesn't build up latency (three
/// times the reserve, when that has grown past 50 ms).
const MAX_QUEUE_SECONDS: f64 = 0.15;

/// The reserve added after running dry soon after starting, its limit,
/// what "soon" is, and how long the queue plays without running dry before
/// a step is given back.
const FILL_STEP: f64 = 0.025;
const MAX_FILL_SECONDS: f64 = 0.125;
const SOON_SECONDS: f64 = 5.0;
const EASE_SECONDS: f64 = 30.0;

/// Sound queued before an empty queue starts to play (and the fill the
/// rate trim aims at).
const PREBUFFER_SECONDS: f64 = 0.05;

/// The largest change of playback rate made to hold the queue at its fill:
/// 0.3 %, about a twentieth of a semitone.
const MAX_RATE_TRIM: f64 = 0.003;

/// What is added to that, in proportion, between twice the prebuffer fill
/// and the full queue: 1.5 %, a quarter of a semitone, reached only when
/// the emulator makes sound faster than the trim above can take.
const MAX_SURPLUS_TRIM: f64 = 0.015;

/// Device frames over which the sound after a skip is blended in from the
/// last frame played (about 3 ms): a skip is then a short dip, not a click.
const BLEND_FRAMES: u16 = 128;

/// The queue between the emulator and the audio device: stereo frames at
/// the machine's rate in, frames at the device's rate out.
struct Stream {
    queue: VecDeque<[f32; 2]>,
    /// Fractional read position between queue[0] and queue[1].
    frac: f64,
    last: [f32; 2],
    /// The rate of what is queued (0 = nothing pushed yet).
    src_rate: u32,
    /// True while playing; false until the queue has filled to the
    /// prebuffer level again after running dry.
    playing: bool,
    /// Times the queue ran dry while playing, and frames thrown away
    /// because the emulator ran ahead of the device (the debug console
    /// reports both).
    underruns: u64,
    dropped: u64,
    /// Device frames of blending left after a skip, and the frame that
    /// was playing when it was made.
    blend: u16,
    blend_from: [f32; 2],
    /// The reserve in seconds: queued before playing starts, and the fill
    /// the rate trim aims at ([`PREBUFFER_SECONDS`] to
    /// [`MAX_FILL_SECONDS`]).
    fill: f64,
    /// Device frames played since playing last started or the reserve
    /// last changed.
    played: u64,
}

impl Stream {
    fn new() -> Stream {
        Stream {
            queue: VecDeque::new(),
            frac: 0.0,
            last: [0.0; 2],
            src_rate: 0,
            playing: false,
            underruns: 0,
            dropped: 0,
            blend: 0,
            blend_from: [0.0; 2],
            fill: PREBUFFER_SECONDS,
            played: 0,
        }
    }

    fn frames_for(&self, seconds: f64) -> usize {
        (f64::from(self.src_rate) * seconds) as usize
    }

    /// Queue signed 16-bit samples at `rate`: mono, or interleaved left
    /// and right when `channels` is 2. A change of rate drops what is
    /// queued (another machine was started). A queue past its limit (the
    /// emulator ran ahead of the device for longer than the rate trim
    /// could follow) keeps its newest sound, as much as the prebuffer
    /// fill: one skip, blended in, and the whole of the queue's room
    /// before the next. (Dropping only what is over the limit left the
    /// queue full, with a skip at every push while the surplus lasted.)
    fn push(&mut self, pcm: &[i16], rate: u32, channels: u8) {
        if rate != self.src_rate {
            self.queue.clear();
            self.frac = 0.0;
            self.playing = false;
            self.blend = 0;
            self.src_rate = rate;
            self.fill = PREBUFFER_SECONDS;
            self.played = 0;
        }
        let f = |v: i16| f32::from(v) / 32768.0;
        if channels >= 2 {
            self.queue
                .extend(pcm.as_chunks::<2>().0.iter().map(|p| [f(p[0]), f(p[1])]));
        } else {
            self.queue.extend(pcm.iter().map(|&v| [f(v), f(v)]));
        }
        let max = self.frames_for(MAX_QUEUE_SECONDS.max(3.0 * self.fill));
        if self.queue.len() > max {
            let keep = self.frames_for(self.fill).max(2).min(max);
            let drop = self.queue.len() - keep;
            self.queue.drain(..drop);
            self.frac = 0.0;
            self.dropped += drop as u64;
            if self.playing {
                self.blend = BLEND_FRAMES;
                self.blend_from = self.last;
            }
        }
    }

    /// How much faster (above 1) or slower the queue is read to bring it
    /// back to the prebuffer fill: up to [`MAX_RATE_TRIM`] either way
    /// within one fill of it, and up to [`MAX_SURPLUS_TRIM`] more from
    /// there to the full queue.
    fn trim(&self) -> f64 {
        let target = self.frames_for(self.fill).max(1) as f64;
        let len = self.queue.len() as f64;
        let error = (len - target) / target;
        let room = self.frames_for(MAX_QUEUE_SECONDS.max(3.0 * self.fill)) as f64 - 2.0 * target;
        let surplus = if room > 0.0 {
            ((len - 2.0 * target) / room).clamp(0.0, 1.0)
        } else {
            0.0
        };
        1.0 + MAX_RATE_TRIM * error.clamp(-1.0, 1.0) + MAX_SURPLUS_TRIM * surplus
    }

    /// The next frame for a device running at `device_rate`.
    fn next(&mut self, device_rate: u32) -> [f32; 2] {
        if !self.playing && self.queue.len() >= self.frames_for(self.fill).max(2) {
            self.playing = true;
            self.played = 0;
        }
        if self.playing && self.queue.len() >= 2 {
            self.played += 1;
            if self.played as f64 > EASE_SECONDS * f64::from(device_rate)
                && self.fill > PREBUFFER_SECONDS
            {
                self.fill = (self.fill - FILL_STEP).max(PREBUFFER_SECONDS);
                self.played = 0;
            }
            let (a, b) = (self.queue[0], self.queue[1]);
            let t = self.frac as f32;
            let mut v = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if self.blend > 0 {
                let w = f32::from(self.blend) / f32::from(BLEND_FRAMES);
                for (v, from) in v.iter_mut().zip(self.blend_from) {
                    *v += (from - *v) * w;
                }
                self.blend -= 1;
            }
            self.frac += f64::from(self.src_rate) / f64::from(device_rate.max(1)) * self.trim();
            while self.frac >= 1.0 && self.queue.len() > 1 {
                self.frac -= 1.0;
                self.queue.pop_front();
            }
            self.last = v;
            v
        } else {
            // Underrun: fade to silence rather than clicking, and wait for
            // the queue to fill again.
            if self.playing {
                self.underruns += 1;
                if (self.played as f64) < SOON_SECONDS * f64::from(device_rate) {
                    self.fill = (self.fill + FILL_STEP).min(MAX_FILL_SECONDS);
                }
            }
            self.playing = false;
            self.blend = 0;
            self.last = [self.last[0] * 0.98, self.last[1] * 0.98];
            self.last
        }
    }
}

pub struct AudioOut {
    shared: Arc<Mutex<Stream>>,
    _stream: cpal::Stream,
}

impl AudioOut {
    /// Open the default output device. Returns `None` (and the emulator
    /// simply runs silent) if there is no usable device.
    pub fn start() -> Option<AudioOut> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let config: cpal::StreamConfig = supported.config();
        let shared = Arc::new(Mutex::new(Stream::new()));
        let err = |e| eprintln!("audio stream error: {e}");
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, shared.clone(), err),
            SampleFormat::I16 => build::<i16>(&device, &config, shared.clone(), err),
            SampleFormat::U16 => build::<u16>(&device, &config, shared.clone(), err),
            _ => return None,
        }
        .ok()?;
        stream.play().ok()?;
        Some(AudioOut {
            shared,
            _stream: stream,
        })
    }

    /// Queue signed 16-bit samples the emulator produced at `rate`: mono,
    /// or interleaved left and right when `channels` is 2.
    pub fn push(&self, pcm: &[i16], rate: u32, channels: u8) {
        self.shared.lock().unwrap().push(pcm, rate, channels);
    }

    /// Underruns and frames dropped so far (see `Stream`).
    pub fn stats(&self) -> (u64, u64) {
        let s = self.shared.lock().unwrap();
        (s.underruns, s.dropped)
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Mutex<Stream>>,
    err: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let rate = config.sample_rate.0;
    device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            let mut s = shared.lock().unwrap();
            for frame in out.chunks_mut(channels) {
                let v = s.next(rate);
                // Left and right on the first two channels; a mono device
                // and any further channel get the two mixed.
                let mid = (v[0] + v[1]) * 0.5;
                for (i, ch) in frame.iter_mut().enumerate() {
                    *ch = T::from_sample(match (channels, i) {
                        (1, _) => mid,
                        (_, 0) => v[0],
                        (_, 1) => v[1],
                        _ => mid,
                    });
                }
            }
        },
        err,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream holding `frames` frames of a ramp at `rate`, already playing.
    fn primed(rate: u32, frames: usize) -> Stream {
        let mut s = Stream::new();
        let pcm: Vec<i16> = (0..frames as i16).collect();
        s.push(&pcm, rate, 1);
        s
    }

    #[test]
    fn mono_goes_to_both_sides_and_stereo_stays_apart() {
        let mut s = Stream::new();
        s.push(&[16384, -16384], 22_254, 1);
        assert_eq!(s.queue[0], [0.5, 0.5]);
        assert_eq!(s.queue[1], [-0.5, -0.5]);
        let mut s = Stream::new();
        s.push(&[16384, -16384, 8192, 0, 99], 44_100, 2);
        assert_eq!(s.queue.len(), 2, "an odd sample at the end is left out");
        assert_eq!(s.queue[0], [0.5, -0.5]);
        assert_eq!(s.queue[1], [0.25, 0.0]);
    }

    #[test]
    fn nothing_plays_until_the_prebuffer_is_there() {
        // 50 ms at 44,100 Hz is 2,205 frames.
        let mut s = Stream::new();
        s.push(&vec![1000; 2 * 2000], 44_100, 2);
        assert_eq!(s.next(44_100), [0.0, 0.0]);
        assert!(!s.playing);
        assert_eq!(s.queue.len(), 2000, "nothing was taken");
        s.push(&vec![1000; 2 * 300], 44_100, 2);
        let v = s.next(44_100);
        assert!(s.playing);
        assert!((v[0] - 1000.0 / 32768.0).abs() < 1e-6);
    }

    #[test]
    fn an_underrun_fades_out_and_waits_for_the_prebuffer_again() {
        let mut s = primed(44_100, 2300);
        for _ in 0..2400 {
            s.next(44_100);
        }
        assert!(!s.playing, "ran dry");
        let v = s.last[0];
        let w = s.next(44_100)[0];
        assert!(w.abs() < v.abs(), "fading: {v} then {w}");
        // A little sound is not enough to start again.
        s.push(&[0; 100], 44_100, 1);
        s.next(44_100);
        assert!(!s.playing);
        // Run dry so soon after starting, it waits for a larger reserve.
        assert!((s.fill - PREBUFFER_SECONDS - FILL_STEP).abs() < 1e-9);
        s.push(&[0; 2300], 44_100, 1);
        s.next(44_100);
        assert!(!s.playing);
        s.push(&[0; 1000], 44_100, 1);
        s.next(44_100);
        assert!(s.playing);
    }

    /// Running dry soon after starting, again and again, builds a reserve
    /// a step at a time up to its limit; half a minute without running dry
    /// gives a step back; another machine starts from 50 ms.
    #[test]
    fn a_queue_that_keeps_running_dry_keeps_more_in_reserve() {
        let mut s = primed(44_100, 2300);
        for k in 1..=6 {
            // Play out what is there, then refill to the reserve.
            while s.queue.len() >= 2 {
                s.next(44_100);
            }
            s.next(44_100);
            assert!(!s.playing);
            let want = (PREBUFFER_SECONDS + FILL_STEP * f64::from(k)).min(MAX_FILL_SECONDS);
            assert!((s.fill - want).abs() < 1e-9, "after {k}: {}", s.fill);
            s.push(&vec![0; s.frames_for(s.fill) + 10], 44_100, 1);
            s.next(44_100);
            assert!(s.playing);
        }
        // Playing for half a minute without running dry: a step back.
        let before = s.fill;
        // (10 ms at a time, as the application pushes a frame's sound.)
        for _ in 0..3100 {
            s.push(&[0; 441], 44_100, 1);
            for _ in 0..441 {
                s.next(44_100);
            }
        }
        assert_eq!(s.underruns, 6);
        assert!((s.fill - (before - FILL_STEP)).abs() < 1e-9, "{}", s.fill);
        s.push(&[0; 10], 22_050, 1);
        assert_eq!(s.fill, PREBUFFER_SECONDS);
    }

    #[test]
    fn the_queue_is_read_at_the_ratio_of_the_two_rates() {
        // 22,050 Hz into a 44,100 Hz device: two device frames per frame,
        // the second halfway to the next.
        let mut s = Stream::new();
        let pcm: Vec<i16> = (0..2000).map(|i| (i * 16) as i16).collect();
        s.push(&pcm, 22_050, 1);
        // Exactly at the prebuffer fill the trim is nil.
        s.queue.truncate(s.frames_for(PREBUFFER_SECONDS));
        let a = s.next(44_100)[0];
        let b = s.next(44_100)[0];
        let c = s.next(44_100)[0];
        let step = 16.0 / 32768.0;
        assert!((b - a - step / 2.0).abs() < step * 0.01, "{a} {b}");
        assert!((c - a - step).abs() < step * 0.01, "{a} {c}");
    }

    #[test]
    fn the_rate_is_trimmed_towards_the_prebuffer_fill_and_no_further() {
        let mut s = primed(44_100, 2205);
        assert!((s.trim() - 1.0).abs() < 1e-9, "at the fill: no trim");
        // A fuller queue is read a little faster, an emptier one slower,
        // never by more than the limit.
        s.push(&[0; 1100], 44_100, 1);
        assert!(s.trim() > 1.001 && s.trim() < 1.0 + MAX_RATE_TRIM);
        s.push(&[0; 1105], 44_100, 1);
        assert!(
            (s.trim() - (1.0 + MAX_RATE_TRIM)).abs() < 1e-9,
            "at twice the fill"
        );
        // Past twice the fill the surplus trim comes in, up to its own
        // limit at the full queue.
        s.push(&[0; 1100], 44_100, 1);
        let t = s.trim() - 1.0 - MAX_RATE_TRIM;
        assert!(
            t > 0.4 * MAX_SURPLUS_TRIM && t < 0.6 * MAX_SURPLUS_TRIM,
            "{t}"
        );
        s.push(&[0; 1105], 44_100, 1);
        assert_eq!(s.queue.len(), 6615);
        assert!((s.trim() - (1.0 + MAX_RATE_TRIM + MAX_SURPLUS_TRIM)).abs() < 1e-9);
        s.queue.truncate(100);
        assert!(s.trim() < 0.998 && s.trim() >= 1.0 - MAX_RATE_TRIM);
        // A second of playing with a second of pushing holds the fill: the
        // producer is 0.1 % fast here.
        let mut s = primed(44_100, 2205);
        s.next(44_100);
        for _ in 0..60 {
            s.push(&[0; 736], 44_100, 1);
            for _ in 0..735 {
                s.next(44_100);
            }
        }
        let fill = s.queue.len();
        assert!((2205..2400).contains(&fill), "{fill}");
    }

    #[test]
    fn the_queue_is_capped_and_a_new_rate_starts_over() {
        let mut s = Stream::new();
        s.push(&vec![0; 6615], 44_100, 1);
        assert_eq!((s.queue.len(), s.dropped), (6615, 0), "150 ms fit");
        // One frame more: the newest 50 ms stay.
        let pcm: Vec<i16> = (0..20_000).map(|i| (i % 30_000) as i16).collect();
        s.push(&pcm, 44_100, 1);
        assert_eq!(s.queue.len(), 2205);
        assert_eq!(s.dropped, 6615 + 20_000 - 2205);
        assert_eq!(s.queue[2204][0], 19_999.0 / 32768.0, "the newest");
        s.next(44_100);
        assert!(s.playing);
        // Another machine: its rate, an empty queue, the prebuffer again.
        s.push(&[1, 2, 3], 22_254, 1);
        assert_eq!(s.src_rate, 22_254);
        assert_eq!(s.queue.len(), 3);
        assert!(!s.playing);
    }

    /// A 100 Hz tone of half scale at 44,100 Hz, `frames` frames from
    /// frame `at`.
    fn tone(at: &mut u64, frames: usize) -> Vec<i16> {
        (0..frames)
            .map(|_| {
                let t = *at as f64 / 44_100.0;
                *at += 1;
                ((t * 100.0 * std::f64::consts::TAU).sin() * 16384.0) as i16
            })
            .collect()
    }

    /// One video frame of real time: the emulator pushes `made` frames of
    /// the tone (none: it is fast-forwarding, silent) and the device takes
    /// 735. Returns the largest step between two frames played and the
    /// loudest frame.
    fn frame(s: &mut Stream, at: &mut u64, made: usize) -> (f32, f32) {
        if made > 0 {
            s.push(&tone(at, made), 44_100, 1);
        }
        let (mut step, mut peak) = (0f32, 0f32);
        for _ in 0..735 {
            let before = s.last[0];
            let v = s.next(44_100)[0];
            step = step.max((v - before).abs());
            peak = peak.max(v.abs());
        }
        (step, peak)
    }

    /// The tone's own largest step, and a skip's share of a blend.
    const TONE_STEP: f32 = 0.5 * 100.0 * std::f32::consts::TAU / 44_100.0;
    const SMOOTH: f32 = 2.0 * TONE_STEP + 1.0 / BLEND_FRAMES as f32;

    #[test]
    fn a_surplus_the_trim_can_take_never_skips() {
        // 1.2 % fast (744 frames made for 735 played): the queue settles
        // between twice its fill and its limit and nothing is dropped.
        let (mut s, mut at) = (Stream::new(), 0);
        for n in 0..1200 {
            let (step, _) = frame(&mut s, &mut at, 744);
            assert!(n < 4 || s.playing);
            assert!(n < 4 || step < 1.1 * TONE_STEP, "frame {n}: {step}");
        }
        assert_eq!((s.dropped, s.underruns), (0, 0));
        assert!((4410..6615).contains(&s.queue.len()), "{}", s.queue.len());
    }

    #[test]
    fn sound_made_faster_than_real_time_is_skipped_smoothly_and_1x_recovers() {
        // The emulator at 127 % with its sound still pushed: 933 frames a
        // video frame against the 735 the device takes, for 20 seconds.
        let (mut s, mut at) = (Stream::new(), 0);
        for _ in 0..8 {
            frame(&mut s, &mut at, 735);
        }
        let mut worst = 0f32;
        for n in 0..1200 {
            let (step, peak) = frame(&mut s, &mut at, 933);
            worst = worst.max(step);
            assert!(s.playing, "frame {n}: still playing");
            assert!(peak > 0.3, "frame {n}: still heard ({peak})");
            assert!(s.queue.len() <= 6615, "frame {n}: {}", s.queue.len());
        }
        assert!(worst < SMOOTH, "no click at a skip: {worst}");
        assert_eq!(s.underruns, 0);
        // A skip takes the queue back to its fill, so they are rare: the
        // room between the fill and the limit lasts over 20 video frames.
        let skips = s.dropped / (6615 + 933 - 2205);
        assert!((40..60).contains(&skips), "{skips} skips in 1,200 frames");
        // Back at 1x (the G4 makes 735 frames for each 733 the device
        // takes, 0.25 % fast): within two seconds the queue is near its
        // fill again, and it stays there, with nothing skipped or run dry.
        let dropped = s.dropped;
        for _ in 0..120 {
            frame(&mut s, &mut at, 737);
        }
        let dropped_settling = s.dropped - dropped;
        assert!(dropped_settling <= 6615, "at most one more skip");
        for n in 0..3600 {
            let (step, peak) = frame(&mut s, &mut at, 737);
            assert!(s.playing && peak > 0.3, "frame {n}");
            assert!(step < 1.1 * TONE_STEP, "frame {n}: {step}");
            assert!(
                (2205..4500).contains(&s.queue.len()),
                "frame {n}: {}",
                s.queue.len()
            );
        }
        assert_eq!(s.dropped - dropped, dropped_settling);
        assert_eq!(s.underruns, 0);
    }

    #[test]
    fn silence_while_fast_forwarding_ends_when_1x_returns() {
        // What the application does above 1x: it pushes nothing. The queue
        // plays out and fades; the first frames at 1x fill the prebuffer
        // and the sound is back, however long the fast-forward lasted.
        let (mut s, mut at) = (Stream::new(), 0);
        for _ in 0..600 {
            frame(&mut s, &mut at, 737);
        }
        assert!(s.playing);
        let mut worst = 0f32;
        for n in 0..7200 {
            let (step, peak) = frame(&mut s, &mut at, 0);
            worst = worst.max(step);
            assert!(n < 8 || (!s.playing && peak < 1e-3), "frame {n}: silent");
        }
        assert!(worst < SMOOTH, "it fades, no click: {worst}");
        assert_eq!((s.underruns, s.dropped), (1, 0));
        assert!(s.queue.len() < 2);
        for n in 0..600 {
            let (step, peak) = frame(&mut s, &mut at, 737);
            assert!(n < 3 || (s.playing && peak > 0.3), "frame {n}: heard again");
            assert!(n < 3 || step < 1.1 * TONE_STEP, "frame {n}: {step}");
        }
        assert_eq!((s.underruns, s.dropped), (1, 0));
        // The same after a burst that overfills the queue on the way back
        // (several frames' sound pushed at once).
        for _ in 0..600 {
            frame(&mut s, &mut at, 0);
        }
        s.push(&tone(&mut at, 30_000), 44_100, 1);
        for n in 0..600 {
            let (_, peak) = frame(&mut s, &mut at, 737);
            assert!(s.playing && peak > 0.3, "frame {n}: heard after the burst");
        }
        assert_eq!(s.underruns, 2);
    }
}
