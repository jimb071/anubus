/// Pixel layouts a machine can expose; frontends convert as needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// 1 bit per pixel, MSB first, 1 = black, rows padded to whole bytes.
    Mono1,
    /// 32-bit 0x00RRGGBB.
    Xrgb8888,
}

#[derive(Clone, Copy, Debug)]
pub struct FrameBuffer<'a> {
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub stride: u32,
    pub format: PixelFormat,
    pub data: &'a [u8],
}

/// What every frontend (desktop, web) drives. A PowerPC Mac crate will
/// implement the same trait.
pub trait Machine {
    /// Run until the next vertical blank / frame boundary.
    fn step_frame(&mut self);
    fn framebuffer(&self) -> FrameBuffer<'_>;
    /// A colour display (indexed through a CLUT, or direct RGB), when the
    /// machine has one; the 1-bit [`Machine::framebuffer`] is then unused.
    fn color_frame(&self) -> Option<crate::colorfb::ColorFrame<'_>> {
        None
    }
    /// Append the signed 16-bit samples produced since the last call: mono,
    /// or interleaved left and right when [`Machine::audio_channels`] is 2.
    fn drain_audio(&mut self, out: &mut Vec<i16>);
    fn audio_sample_rate(&self) -> u32;
    /// Channels in what [`Machine::drain_audio`] returns: 1, or 2 for
    /// interleaved left and right samples.
    fn audio_channels(&self) -> u8 {
        1
    }
    /// ADB-style raw key code (0..=0x7F) press/release.
    fn key_event(&mut self, adb_code: u8, down: bool);
    fn mouse_move(&mut self, dx: i16, dy: i16);
    fn mouse_button(&mut self, down: bool);
    /// Insert a floppy image (already stripped of container headers).
    fn insert_floppy(&mut self, drive: usize, image: Vec<u8>);
    fn reset(&mut self);
}
