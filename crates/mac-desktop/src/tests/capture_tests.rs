use crate::capture::*;
use std::path::{Path, PathBuf};

/// A folder of its own under the system's temporary one.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mac-capture-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A picture that differs with `n`: a gradient with a moving bar.
fn picture(w: u32, h: u32, n: u32) -> Picture {
    let mut xrgb = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let bar = if (x + n * 4) % 64 < 8 { 0x00FF_FFFF } else { 0 };
            xrgb.push(((x * 255 / w) << 16 | (y * 255 / h) << 8 | 0x40) ^ bar);
        }
    }
    Picture { w, h, xrgb }
}

/// A screenshot is a PNG a decoder gives the same pixels back from.
#[test]
fn a_screenshot_is_a_png_of_the_picture() {
    let p = Picture {
        w: 3,
        h: 2,
        xrgb: vec![
            0x00FF_0000,
            0x0000_FF00,
            0x0000_00FF,
            0,
            0x00E8_E8E0,
            0x0012_3456,
        ],
    };
    let png = png(&p);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    // IHDR: 3 x 2, 8 bits, RGB.
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(&png[16..29], &[0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0, 0, 0]);
    // IDAT follows IHDR's checksum: its length, name and data.
    let len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
    assert_eq!(&png[37..41], b"IDAT");
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + len]).unwrap();
    assert_eq!(
        raw,
        [
            0, 0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, // row 0
            0, 0, 0, 0, 0xE8, 0xE8, 0xE0, 0x12, 0x34, 0x56, // row 1
        ]
    );
    assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    // A screen-sized picture compresses (the old encoder stored it).
    let big = picture(640, 480, 0);
    assert!(crate::capture::png(&big).len() < 640 * 480);
}

/// A picture of another size is scaled into the recording's, centred.
#[test]
fn a_picture_of_another_size_is_fitted_into_the_recording() {
    let src = vec![0x00AA_AAAAu32; 4 * 2];
    assert_eq!(fit(&src, (4, 2), (4, 2)), src);
    // 4x2 into 8x8: twice the size, bars of black above and below.
    let out = fit(&src, (4, 2), (8, 8));
    assert_eq!(out.len(), 64);
    assert!(out[..16].iter().all(|&p| p == 0));
    assert!(out[16..48].iter().all(|&p| p == 0x00AA_AAAA));
    assert!(out[48..].iter().all(|&p| p == 0));
    // Larger into smaller: shrunk, nothing out of range.
    let big = vec![0x0011_2233u32; 100 * 50];
    let out = fit(&big, (100, 50), (20, 20));
    assert_eq!(out.iter().filter(|&&p| p == 0x0011_2233).count(), 20 * 10);
}

#[test]
fn nal_units_are_split_at_their_start_codes() {
    let stream = [
        0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4, 5, 0,
    ];
    let nals = nal_units(&stream);
    assert_eq!(nals, [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 4, 5, 0]]);
    assert!(nal_units(&[1, 2, 3]).is_empty());
}

/// What ffmpeg is asked: raw frames at the Mac's frame rate over two,
/// then the sound added without encoding the video again.
#[test]
fn ffmpeg_is_given_the_frame_size_rate_and_files() {
    let v = ffmpeg_video_args((800, 600), Path::new("out.video.mp4"));
    let has = |a: &str, b: &str| v.windows(2).any(|w| w[0] == a && w[1] == b);
    assert!(has("-s", "800x600"));
    assert!(has("-r", "6015/200"), "{v:?}");
    assert!(has("-pix_fmt", "bgr0"));
    assert!(has("-i", "pipe:0"));
    assert_eq!(v.last().unwrap(), "out.video.mp4");
    let m = ffmpeg_mux_args(Path::new("v.mp4"), Path::new("s.wav"), Path::new("o.mp4"));
    let has = |a: &str, b: &str| m.windows(2).any(|w| w[0] == a && w[1] == b);
    assert!(has("-c:v", "copy") && has("-c:a", "aac"));
    assert_eq!(m.last().unwrap(), "o.mp4");
    let h = wav_header(22_050, 2, 1000);
    assert_eq!(&h[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 1036);
    assert_eq!(u32::from_le_bytes(h[24..28].try_into().unwrap()), 22_050);
    assert_eq!(u16::from_le_bytes(h[32..34].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 1000);
}

/// The built-in encoder end to end: frames in, an MP4 out that a reader
/// finds one H.264 track of the right size and length in, and whose
/// first frame decodes to the picture that went in.
#[test]
fn the_built_in_encoder_writes_an_mp4_that_plays_back() {
    let dir = scratch("builtin");
    let path = dir.join("test.mp4");
    // An odd size: the recording is made even.
    let (w, h) = (321u32, 200u32);
    let mut r = Recorder::start(&path, (w, h), Backend::BuiltIn).unwrap();
    assert!(r.status().starts_with("REC 00:00 (built-in"));
    let mut asked = 0;
    let mut emulated = 0u32;
    // 60 frames one at a time, then twice four at once (the emulator
    // at 4x), then a picture of another size (a mode change).
    for n in 0..60 {
        assert!(r.frames(1, || {
            asked += 1;
            picture(w, h, n)
        }));
        emulated += 1;
        // (Sound is not kept by this encoder.)
        r.audio(&[1, 2, 3, 4], 22_050, 2);
    }
    for n in 0..2 {
        assert!(r.frames(4, || {
            asked += 1;
            picture(w, h, 60 + n)
        }));
        emulated += 4;
    }
    for n in 0..10 {
        assert!(r.frames(1, || {
            asked += 1;
            picture(640, 480, n)
        }));
        emulated += 1;
    }
    // One picture for every second frame, or one for a run of several.
    assert_eq!(asked, 30 + 2 + 5);
    assert_eq!(r.status(), "REC 00:01 (built-in encoder, no sound)");
    let dropped = r.dropped;
    let report = r.finish().unwrap();
    assert!(!report.sound);
    assert_eq!(report.frames + dropped, 37);

    let file = std::fs::File::open(&path).unwrap();
    let size = file.metadata().unwrap().len();
    assert!(size > 1000, "{size} bytes");
    let mut mp4 = mp4::Mp4Reader::read_header(std::io::BufReader::new(file), size).unwrap();
    assert_eq!(mp4.tracks().len(), 1);
    let track = &mp4.tracks()[&1];
    assert_eq!((track.width(), track.height()), (322, 200));
    assert_eq!(track.timescale(), TIMESCALE);
    assert_eq!(u64::from(track.sample_count()), report.frames);
    // The video is as long as the Mac ran: 78 frames of 100 ticks.
    assert_eq!(emulated, 78);
    let ticks = track.duration().as_secs_f64() * f64::from(TIMESCALE);
    assert!((ticks - 7800.0).abs() < 2.0, "{ticks} ticks");
    // The first sample is a key frame; with the parameter sets in front
    // it decodes to the first picture.
    let sps = track.sequence_parameter_set().unwrap().to_vec();
    let pps = track.picture_parameter_set().unwrap().to_vec();
    let first = mp4.read_sample(1, 1).unwrap().unwrap();
    assert!(first.is_sync);
    let mut stream = Vec::new();
    for nal in [&sps[..], &pps[..]] {
        stream.extend_from_slice(&[0, 0, 0, 1]);
        stream.extend_from_slice(nal);
    }
    let mut at = 0;
    while at + 4 <= first.bytes.len() {
        let n = u32::from_be_bytes(first.bytes[at..at + 4].try_into().unwrap()) as usize;
        stream.extend_from_slice(&[0, 0, 0, 1]);
        stream.extend_from_slice(&first.bytes[at + 4..at + 4 + n]);
        at += 4 + n;
    }
    use openh264::formats::YUVSource;
    let mut decoder = openh264::decoder::Decoder::new().unwrap();
    let yuv = decoder.decode(&stream).unwrap().expect("a picture");
    assert_eq!(yuv.dimensions(), (322, 200));
    let mut rgb = vec![0u8; 322 * 200 * 3];
    yuv.write_rgb8(&mut rgb);
    // The gradient: red grows to the right, green downwards (lossy, so
    // roughly), away from the moving bar.
    let px = |x: usize, y: usize| &rgb[(y * 322 + x) * 3..(y * 322 + x) * 3 + 3];
    let want = picture(w, h, 0);
    for (x, y) in [(40usize, 20usize), (300, 100), (170, 190)] {
        let p = want.xrgb[y * w as usize + x];
        let got = px(x, y);
        for (c, shift) in [(0, 16), (1, 8), (2, 0)] {
            let d = i32::from(got[c]) - ((p >> shift) & 0xFF) as i32;
            assert!(d.abs() < 40, "({x},{y}) channel {c}: {got:?} vs {p:06X}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without ffmpeg at the path given, a recording with it does not
/// start (and leaves nothing behind); the app then uses the built-in
/// encoder, which `find_ffmpeg` decides.
#[test]
fn a_missing_ffmpeg_is_reported() {
    let dir = scratch("noffmpeg");
    let path = dir.join("x.mp4");
    let missing = dir.join("no-such-ffmpeg-here");
    let err = Recorder::start(&path, (64, 48), Backend::Ffmpeg(missing)).err();
    assert!(err.is_some_and(|e| e.contains("ffmpeg did not start")));
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
