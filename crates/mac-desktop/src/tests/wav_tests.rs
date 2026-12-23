use crate::*;

#[test]
fn a_stereo_wav_is_read_as_averaged_mono_samples() {
    let mut w = b"RIFF".to_vec();
    w.extend_from_slice(&0u32.to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    w.extend_from_slice(&22050u32.to_le_bytes());
    w.extend_from_slice(&(22050u32 * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&8u32.to_le_bytes());
    for v in [100i16, 300, -50, 50] {
        w.extend_from_slice(&v.to_le_bytes());
    }
    let p = std::env::temp_dir().join(format!("chime-test-{}.wav", std::process::id()));
    std::fs::write(&p, &w).unwrap();
    let got = read_wav_mono(&p);
    std::fs::remove_file(&p).ok();
    assert_eq!(got, Some((vec![200, 0], 22050)));
    assert!(read_wav_mono(Path::new("no/such/file.wav")).is_none());
}
