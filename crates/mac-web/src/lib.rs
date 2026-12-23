//! WebAssembly frontend: a thin wasm-bindgen wrapper around [`Mac68k`].
//!
//! The browser side (`web/`) owns the DOM: it draws the framebuffer on a
//! `<canvas>` with `ImageData`, forwards keyboard/mouse events to
//! [`Emulator::key`], [`Emulator::mouse_move`] and [`Emulator::mouse_button`],
//! and plays the audio returned by [`Emulator::drain_audio`] through an
//! AudioWorklet ring buffer. Keeping the DOM glue in JavaScript keeps this
//! crate testable natively.

use mac_classic::{Mac68k, Model, SCREEN_H, SCREEN_W};
use mac_core::{Machine, PixelFormat};
use wasm_bindgen::prelude::*;

/// Browser-facing emulator handle.
#[wasm_bindgen]
pub struct Emulator {
    mac: Mac68k,
    rgba: Vec<u8>,
    pcm: Vec<i16>,
}

#[wasm_bindgen]
impl Emulator {
    /// Create a machine. `model` is `"se"` or `"classic"`; `ram_kb` must be a
    /// power of two up to 4096.
    #[wasm_bindgen(constructor)]
    pub fn new(rom: &[u8], model: &str, ram_kb: u32) -> Result<Emulator, JsError> {
        let model = match model {
            "se" => Model::Se,
            "classic" => Model::Classic,
            other => return Err(JsError::new(&format!("unknown model {other:?}"))),
        };
        if !matches!(rom.len(), 0x4_0000 | 0x8_0000) {
            return Err(JsError::new("ROM must be 256 KB or 512 KB"));
        }
        if !ram_kb.is_power_of_two() || ram_kb > 4096 {
            return Err(JsError::new("RAM must be a power of two up to 4096 KB"));
        }
        Ok(Emulator {
            mac: Mac68k::new(model, rom.to_vec(), ram_kb as usize * 1024),
            rgba: vec![0; (SCREEN_W * SCREEN_H * 4) as usize],
            pcm: Vec::new(),
        })
    }

    pub fn width(&self) -> u32 {
        SCREEN_W
    }

    pub fn height(&self) -> u32 {
        SCREEN_H
    }

    /// Audio sample rate of [`Emulator::drain_audio`] output.
    pub fn audio_rate(&self) -> u32 {
        self.mac.audio_sample_rate()
    }

    /// Mount a floppy image (raw or Disk Copy 4.2). Returns false if the
    /// drive cannot read it (e.g. 1.44 MB in an SE).
    pub fn insert_floppy(&mut self, image: &[u8]) -> bool {
        self.mac.mount_floppy(image.to_vec(), false)
    }

    /// Attach a SCSI hard disk image at ID 0.
    pub fn attach_hard_disk(&mut self, image: &[u8]) {
        self.mac.attach_scsi_disk(0, image.to_vec());
    }

    /// Hold a floppy for the external drive until the Finder is running,
    /// then insert it. Returns false if the drive cannot read the image.
    pub fn insert_floppy2(&mut self, image: &[u8]) -> bool {
        self.mac.queue_floppy2(image.to_vec())
    }

    /// Attach a second SCSI disk at ID 1. A bare HFS volume (`.hfv`) is
    /// wrapped with a partition map and `driver` (Apple's SCSI driver code).
    pub fn attach_hard_disk2(
        &mut self,
        image: &[u8],
        driver: Option<Vec<u8>>,
    ) -> Result<(), JsError> {
        let disk = mac_core::hda::ensure_partitioned(image, driver.as_deref())
            .map_err(|e| JsError::new(&e))?;
        self.mac.attach_scsi_disk(1, disk);
        Ok(())
    }

    /// Emulate one video frame (1/60.15 s).
    pub fn step_frame(&mut self) {
        self.mac.step_frame();
    }

    /// Run frames unthrottled until the silent cold boot is over (or `max`
    /// frames have run); returns the frames executed.
    pub fn fast_boot(&mut self, max: u32) -> u32 {
        let mut n = 0;
        while n < max && !self.mac.boot_pacing_done() {
            self.mac.step_frame();
            n += 1;
        }
        self.pcm.clear();
        self.mac.drain_audio(&mut self.pcm);
        n
    }

    pub fn boot_done(&self) -> bool {
        self.mac.boot_pacing_done()
    }

    /// The screen as RGBA bytes (width x height x 4) for `ImageData`.
    pub fn render(&mut self) -> Vec<u8> {
        let fb = self.mac.framebuffer();
        debug_assert_eq!(fb.format, PixelFormat::Mono1);
        blit_mono_to_rgba(
            fb.data,
            fb.stride as usize,
            fb.width as usize,
            fb.height as usize,
            &mut self.rgba,
        );
        self.rgba.clone()
    }

    /// Audio produced since the last call, as floats in -1.0..=1.0.
    pub fn drain_audio(&mut self) -> Vec<f32> {
        self.pcm.clear();
        self.mac.drain_audio(&mut self.pcm);
        self.pcm.iter().map(|&s| f32::from(s) / 32768.0).collect()
    }

    /// Key event with a raw ADB key code.
    pub fn key(&mut self, adb_code: u8, down: bool) {
        self.mac.key_event(adb_code, down);
    }

    pub fn mouse_move(&mut self, dx: i16, dy: i16) {
        self.mac.mouse_move(dx, dy);
    }

    pub fn mouse_button(&mut self, down: bool) {
        self.mac.mouse_button(down);
    }
}

/// Convert the 1-bit framebuffer (1 = black) into opaque RGBA pixels.
pub fn blit_mono_to_rgba(data: &[u8], stride: usize, width: usize, height: usize, out: &mut [u8]) {
    const WHITE: [u8; 4] = [0xE8, 0xE8, 0xE0, 0xFF];
    const BLACK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
    for y in 0..height {
        let row = &data[y * stride..];
        for x in 0..width {
            let bit = (row[x / 8] >> (7 - x % 8)) & 1;
            let px = if bit != 0 { BLACK } else { WHITE };
            let o = (y * width + x) * 4;
            out[o..o + 4].copy_from_slice(&px);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_blit_maps_bits_to_pixels() {
        let data = [0b1010_0000u8, 0b0000_0001];
        let mut out = vec![0u8; 16 * 4];
        blit_mono_to_rgba(&data, 2, 16, 1, &mut out);
        assert_eq!(&out[0..4], &[0, 0, 0, 0xFF]); // bit set -> black
        assert_eq!(out[4], 0xE8); // bit clear -> white
        assert_eq!(&out[8..12], &[0, 0, 0, 0xFF]);
        assert_eq!(&out[15 * 4..15 * 4 + 4], &[0, 0, 0, 0xFF]);
    }

    #[test]
    fn emulator_boots_and_produces_frames_and_audio() {
        let Ok(rom) = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../roms/MacSE_B2E362A8.rom"
        )) else {
            return;
        };
        let mut e = Emulator::new(&rom, "se", 1024).unwrap();
        for _ in 0..60 {
            e.step_frame();
        }
        let px = e.render();
        assert_eq!(px.len(), (SCREEN_W * SCREEN_H * 4) as usize);
        let audio = e.drain_audio();
        assert_eq!(audio.len(), 60 * 370);
        assert!(audio.iter().any(|s| s.abs() > 0.01), "startup tone");
    }
}
