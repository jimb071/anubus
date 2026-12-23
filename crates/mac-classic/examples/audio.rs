//! Boot and report the sound produced (peak per second), optionally writing a WAV.
use mac_classic::Mac68k;
use mac_core::Machine;

fn main() {
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/MacSE_B2E362A8.rom"
    ))
    .unwrap();
    let mut m = Mac68k::new_se(rom, 0x10_0000);
    let frames: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1700);
    let mut pcm: Vec<i16> = Vec::new();
    for f in 0..frames {
        m.step_frame();
        let n = pcm.len();
        m.drain_audio(&mut pcm);
        let peak = pcm[n..]
            .iter()
            .map(|s| i32::from(*s).abs())
            .max()
            .unwrap_or(0);
        if peak > 0 {
            println!(
                "frame {f}: peak {peak} vol={} muted={}",
                m.bus.sound_volume(),
                m.bus.sound_muted()
            );
        }
    }
    if let Some(path) = std::env::args().nth(2) {
        let mut wav = Vec::new();
        let data_len = (pcm.len() * 2) as u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&22_254u32.to_le_bytes());
        wav.extend_from_slice(&(22_254u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for s in &pcm {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, wav).unwrap();
    }
}
