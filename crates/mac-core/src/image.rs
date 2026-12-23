//! Tiny dependency-free PNG writer: grey (framebuffer dumps) and RGBA (the
//! disk manager's picture exports).

use crate::machine::{FrameBuffer, PixelFormat};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encode rows of `bpp`-byte pixels as a PNG of colour type `color`
/// (stored, uncompressed deflate).
fn encode_png(width: u32, height: u32, bpp: usize, color: u8, pixels: &[u8]) -> Vec<u8> {
    assert_eq!(pixels.len(), width as usize * height as usize * bpp);
    let mut raw = Vec::with_capacity(pixels.len() + height as usize);
    for row in pixels.chunks((width as usize * bpp).max(1)) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, color, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Encode 8-bit grayscale pixels as a PNG (stored/uncompressed deflate).
pub fn encode_gray_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    encode_png(width, height, 1, 0, pixels)
}

/// Encode RGBA pixels (8 bits a channel, not premultiplied) as a PNG.
pub fn encode_rgba_png(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    encode_png(width, height, 4, 6, pixels.as_flattened())
}

/// Convert a 1-bit-per-pixel frame (1 = black) to 8-bit gray pixels.
pub fn mono_to_gray(fb: &FrameBuffer<'_>) -> Vec<u8> {
    assert_eq!(fb.format, PixelFormat::Mono1);
    let mut px = Vec::with_capacity((fb.width * fb.height) as usize);
    for y in 0..fb.height {
        let row = &fb.data[(y * fb.stride) as usize..];
        for x in 0..fb.width {
            let bit = (row[(x / 8) as usize] >> (7 - x % 8)) & 1;
            px.push(if bit != 0 { 0 } else { 255 });
        }
    }
    px
}

/// Encode a framebuffer as a PNG.
pub fn framebuffer_png(fb: &FrameBuffer<'_>) -> Vec<u8> {
    encode_gray_png(fb.width, fb.height, &mono_to_gray(fb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_has_signature_and_chunks() {
        let png = encode_gray_png(2, 2, &[0, 255, 255, 0]);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.ends_with(&[0xAE, 0x42, 0x60, 0x82]));
    }

    #[test]
    fn rgba_png_has_colour_type_6() {
        let png = encode_rgba_png(1, 2, &[[255, 0, 0, 255], [0, 0, 255, 128]]);
        // IHDR: width 1, height 2, depth 8, colour type 6.
        assert_eq!(&png[16..26], &[0, 0, 0, 1, 0, 0, 0, 2, 8, 6]);
        assert!(png.windows(8).any(|w| w == [0, 255, 0, 0, 255, 0, 0, 0]));
    }

    #[test]
    fn mono_unpacks_msb_first() {
        let data = [0b1000_0000u8, 0, 0, 0];
        let fb = FrameBuffer {
            width: 16,
            height: 2,
            stride: 2,
            format: PixelFormat::Mono1,
            data: &data,
        };
        let px = mono_to_gray(&fb);
        assert_eq!(px[0], 0);
        assert_eq!(px[1], 255);
    }
}
