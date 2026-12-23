//! Rectangle operations on a packed frame buffer: the 2D engine of the
//! virtual colour video card (`nubus::VideoCard`).
//!
//! A [`Surface`] is a view of video RAM in one of the Macintosh pixel
//! formats: 1, 2, 4 or 8 bits per pixel (most significant bits first), 16
//! bits (big-endian 1-5-5-5) or 32 bits (big-endian `00RRGGBB`). Every
//! operation clips to the surface, works in place on the same bytes the
//! processor reads and writes, and gives exactly the pixels a loop of
//! single-pixel reads and writes would give (that is what the tests compare
//! against), so software that looks at the frame buffer sees no difference.

/// A rectangle in pixels; `w` or `h` of zero or less is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// From QuickDraw edges (top, left, bottom, right).
    pub fn from_edges(top: i32, left: i32, bottom: i32, right: i32) -> Rect {
        Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect {
            x,
            y,
            w: (r - x).max(0),
            h: (b - y).max(0),
        }
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        !self.is_empty() && !o.is_empty() && !self.intersect(o).is_empty()
    }

    pub fn contains(&self, o: &Rect) -> bool {
        o.is_empty() || self.intersect(o) == *o
    }

    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }
}

/// Video RAM seen as `width` x `height` pixels of `bits` each.
pub struct Surface<'a> {
    pub vram: &'a mut [u8],
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub stride: usize,
    /// 1, 2, 4, 8, 16 or 32.
    pub bits: u32,
}

impl Surface<'_> {
    /// Whether the geometry fits the video RAM and the depth is one of ours.
    pub fn valid(&self) -> bool {
        matches!(self.bits, 1 | 2 | 4 | 8 | 16 | 32)
            && self.width > 0
            && self.height > 0
            && self.stride * 8 >= self.width as usize * self.bits as usize
            && self.stride * self.height as usize <= self.vram.len()
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    /// The largest pixel value of the depth (also the mask of a pixel).
    pub fn pixel_mask(&self) -> u32 {
        match self.bits {
            32 => 0xFFFF_FFFF,
            b => (1u32 << b) - 1,
        }
    }

    /// One pixel (inside the surface).
    pub fn get(&self, x: usize, y: usize) -> u32 {
        let row = y * self.stride;
        match self.bits {
            32 => {
                let i = row + x * 4;
                u32::from_be_bytes([
                    self.vram[i],
                    self.vram[i + 1],
                    self.vram[i + 2],
                    self.vram[i + 3],
                ])
            }
            16 => {
                let i = row + x * 2;
                u32::from(u16::from_be_bytes([self.vram[i], self.vram[i + 1]]))
            }
            8 => u32::from(self.vram[row + x]),
            b => {
                let bit = x * b as usize;
                let shift = 8 - b as usize - (bit & 7);
                u32::from(self.vram[row + bit / 8] >> shift) & self.pixel_mask()
            }
        }
    }

    /// Set one pixel (inside the surface) to the low `bits` of `v`.
    pub fn put(&mut self, x: usize, y: usize, v: u32) {
        let row = y * self.stride;
        match self.bits {
            32 => self.vram[row + x * 4..row + x * 4 + 4].copy_from_slice(&v.to_be_bytes()),
            16 => {
                self.vram[row + x * 2..row + x * 2 + 2].copy_from_slice(&(v as u16).to_be_bytes())
            }
            8 => self.vram[row + x] = v as u8,
            b => {
                let bit = x * b as usize;
                let shift = 8 - b as usize - (bit & 7);
                let mask = (self.pixel_mask() as u8) << shift;
                let byte = &mut self.vram[row + bit / 8];
                *byte = (*byte & !mask) | (((v as u8) << shift) & mask);
            }
        }
    }

    /// `r` clipped to the surface as (x, y, w, h), `None` when nothing is left.
    fn clip(&self, r: Rect) -> Option<(usize, usize, usize, usize)> {
        if !self.valid() {
            return None;
        }
        let c = r.intersect(&self.bounds());
        (!c.is_empty()).then_some((c.x as usize, c.y as usize, c.w as usize, c.h as usize))
    }

    /// Set every pixel of `r` to `pixel`. Returns whether anything was drawn.
    pub fn fill(&mut self, r: Rect, pixel: u32) -> bool {
        let Some((x, y, w, h)) = self.clip(r) else {
            return false;
        };
        let pixel = pixel & self.pixel_mask();
        match self.bits {
            8 => {
                for row in y..y + h {
                    let a = row * self.stride + x;
                    self.vram[a..a + w].fill(pixel as u8);
                }
            }
            16 | 32 => {
                let n = self.bits as usize / 8;
                let bytes = pixel.to_be_bytes();
                let px = &bytes[4 - n..];
                // One row, then the same bytes for the others.
                let first = y * self.stride + x * n;
                for c in self.vram[first..first + w * n].chunks_exact_mut(n) {
                    c.copy_from_slice(px);
                }
                for row in y + 1..y + h {
                    let a = row * self.stride + x * n;
                    self.vram.copy_within(first..first + w * n, a);
                }
            }
            _ => {
                for row in y..y + h {
                    self.fill_span(x, row, w, pixel);
                }
            }
        }
        true
    }

    /// A horizontal run of one pixel value at a depth below 8 bits: whole
    /// bytes in the middle, single pixels at the ragged ends.
    fn fill_span(&mut self, x: usize, y: usize, w: usize, pixel: u32) {
        let per_byte = 8 / self.bits as usize;
        let mut byte = 0u8;
        for _ in 0..per_byte {
            byte = (byte << self.bits) | pixel as u8;
        }
        let (mut cx, end) = (x, x + w);
        while cx < end && !cx.is_multiple_of(per_byte) {
            self.put(cx, y, pixel);
            cx += 1;
        }
        let whole = (end - cx) / per_byte;
        let a = y * self.stride + cx / per_byte;
        self.vram[a..a + whole].fill(byte);
        cx += whole * per_byte;
        while cx < end {
            self.put(cx, y, pixel);
            cx += 1;
        }
    }

    /// Fill `r` with an 8x8 one-bit pattern (row `n` is `pat[n]`, its most
    /// significant bit the leftmost pixel): `fg` where a bit is set, `bg`
    /// where it is clear. The pattern's top-left corner lies at `origin` and
    /// repeats from there in both directions.
    pub fn pattern(&mut self, r: Rect, pat: [u8; 8], fg: u32, bg: u32, origin: (i32, i32)) -> bool {
        if pat == [0xFF; 8] {
            return self.fill(r, fg);
        }
        if pat == [0; 8] {
            return self.fill(r, bg);
        }
        let Some((x, y, w, h)) = self.clip(r) else {
            return false;
        };
        for row in y..y + h {
            let bits = pat[(row as i32 - origin.1).rem_euclid(8) as usize];
            for col in x..x + w {
                let n = (col as i32 - origin.0).rem_euclid(8);
                let v = if bits & (0x80 >> n) != 0 { fg } else { bg };
                self.put(col, row, v);
            }
        }
        true
    }

    /// Complement every bit of the pixels of `r`.
    pub fn invert(&mut self, r: Rect) -> bool {
        let Some((x, y, w, h)) = self.clip(r) else {
            return false;
        };
        let mask = self.pixel_mask();
        for row in y..y + h {
            if self.bits >= 8 {
                let n = self.bits as usize / 8;
                let a = row * self.stride + x * n;
                for b in &mut self.vram[a..a + w * n] {
                    *b = !*b;
                }
            } else {
                for col in x..x + w {
                    let v = self.get(col, row);
                    self.put(col, row, !v & mask);
                }
            }
        }
        true
    }

    /// Copy the pixels of a `dst`-sized rectangle whose top-left corner is
    /// `src` to `dst`, as if through a temporary copy (the two may overlap in
    /// any direction). Only pixels whose source and destination both lie
    /// inside the surface are copied. Returns whether anything was copied.
    pub fn copy(&mut self, src: (i32, i32), dst: Rect) -> bool {
        if !self.valid() {
            return false;
        }
        let (dx, dy) = (dst.x - src.0, dst.y - src.1);
        // Destination pixels on the surface whose sources are on it too.
        let d = dst
            .intersect(&self.bounds())
            .intersect(&self.bounds().offset(dx, dy));
        if d.is_empty() {
            return false;
        }
        let (x, y, w, h) = (d.x as usize, d.y as usize, d.w as usize, d.h as usize);
        let (sx, sy) = ((d.x - dx) as usize, (d.y - dy) as usize);
        if (dx, dy) == (0, 0) {
            return true;
        }
        // Rows from the far end when moving down, so no source row is
        // overwritten before it is read.
        let rows: Box<dyn Iterator<Item = usize>> = if dy > 0 {
            Box::new((0..h).rev())
        } else {
            Box::new(0..h)
        };
        for r in rows {
            if self.bits >= 8 {
                let n = self.bits as usize / 8;
                let from = (sy + r) * self.stride + sx * n;
                let to = (y + r) * self.stride + x * n;
                // `copy_within` is a memmove: right for overlapping spans.
                self.vram.copy_within(from..from + w * n, to);
            } else if dy == 0 && dx > 0 {
                for c in (0..w).rev() {
                    let v = self.get(sx + c, sy + r);
                    self.put(x + c, y + r, v);
                }
            } else {
                for c in 0..w {
                    let v = self.get(sx + c, sy + r);
                    self.put(x + c, y + r, v);
                }
            }
        }
        true
    }

    /// Copy several rectangles by the same distance `delta` (x, y) from
    /// their sources, as if every source pixel were read before any is
    /// written: the pieces of one clipped copy, which may overlap each
    /// other's sources. `dst` are the destination rectangles.
    pub fn copy_many(&mut self, delta: (i32, i32), dst: &[Rect]) -> bool {
        match dst {
            [] => false,
            [one] => self.copy((one.x - delta.0, one.y - delta.1), *one),
            _ => {
                if !self.valid() {
                    return false;
                }
                let bounds = self.bounds();
                let mut saved: Vec<(Rect, Vec<u32>)> = Vec::new();
                for r in dst {
                    let d = r
                        .intersect(&bounds)
                        .intersect(&bounds.offset(delta.0, delta.1));
                    if d.is_empty() {
                        continue;
                    }
                    let mut px = Vec::with_capacity((d.w * d.h) as usize);
                    for y in d.y..d.y + d.h {
                        for x in d.x..d.x + d.w {
                            px.push(self.get((x - delta.0) as usize, (y - delta.1) as usize));
                        }
                    }
                    saved.push((d, px));
                }
                for (d, px) in &saved {
                    let mut it = px.iter();
                    for y in d.y..d.y + d.h {
                        for x in d.x..d.x + d.w {
                            if let Some(v) = it.next() {
                                self.put(x as usize, y as usize, *v);
                            }
                        }
                    }
                }
                !saved.is_empty()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEPTHS: [u32; 6] = [1, 2, 4, 8, 16, 32];

    /// A 37x23 frame (odd sizes, rows padded to 4 bytes) of pseudo-random
    /// pixels, with 16 guard bytes after it.
    fn frame(bits: u32) -> (Vec<u8>, usize) {
        let stride = (37 * bits as usize).div_ceil(8).next_multiple_of(4);
        let mut v = vec![0u8; stride * 23 + 16];
        let mut s = 0x1234_5678u32;
        for b in v.iter_mut() {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (s >> 24) as u8;
        }
        (v, stride)
    }

    fn surface(v: &mut [u8], stride: usize, bits: u32) -> Surface<'_> {
        Surface {
            vram: v,
            width: 37,
            height: 23,
            stride,
            bits,
        }
    }

    /// All pixels as a grid, read one by one.
    fn pixels(v: &mut [u8], stride: usize, bits: u32) -> Vec<Vec<u32>> {
        let s = surface(v, stride, bits);
        (0..23)
            .map(|y| (0..37).map(|x| s.get(x, y)).collect())
            .collect()
    }

    /// The bytes that are not pixels (row padding, guard) must never change.
    fn padding(v: &[u8], stride: usize, bits: u32) -> Vec<u8> {
        let used_bits = 37 * bits as usize;
        let mut out = Vec::new();
        for y in 0..23 {
            let row = &v[y * stride..(y + 1) * stride];
            // Whole unused bytes and the unused bits of the last used byte.
            out.extend_from_slice(&row[used_bits.div_ceil(8)..]);
            if !used_bits.is_multiple_of(8) {
                out.push(row[used_bits / 8] & (0xFF >> (used_bits % 8)));
            }
        }
        out.extend_from_slice(&v[stride * 23..]);
        out
    }

    #[test]
    fn get_and_put_address_single_pixels_at_every_depth() {
        for bits in DEPTHS {
            let (mut v, stride) = frame(bits);
            let mask = surface(&mut v, stride, bits).pixel_mask();
            let before = pixels(&mut v, stride, bits);
            let pad = padding(&v, stride, bits);
            surface(&mut v, stride, bits).put(36, 22, 0xA5A5_A5A5);
            surface(&mut v, stride, bits).put(0, 0, 0x5A5A_5A5A);
            surface(&mut v, stride, bits).put(17, 9, 1);
            let after = pixels(&mut v, stride, bits);
            for y in 0..23 {
                for x in 0..37 {
                    let want = match (x, y) {
                        (36, 22) => 0xA5A5_A5A5 & mask,
                        (0, 0) => 0x5A5A_5A5A & mask,
                        (17, 9) => 1,
                        _ => before[y][x],
                    };
                    assert_eq!(after[y][x], want, "{bits} bits at ({x},{y})");
                }
            }
            assert_eq!(padding(&v, stride, bits), pad, "{bits} bits: padding");
        }
    }

    #[test]
    fn fills_solid_and_patterned_rectangles_clipped_to_the_surface() {
        let rects = [
            Rect::new(3, 2, 20, 11),
            Rect::new(-5, -5, 12, 9),
            Rect::new(30, 18, 50, 50),
            Rect::new(1, 1, 1, 1),
            Rect::new(0, 0, 37, 23),
            Rect::new(-100, -100, 400, 400),
            Rect::new(7, 5, 9, 1),
        ];
        let pat = [0xAA, 0x55, 0xF0, 0x0F, 0x81, 0x18, 0xFF, 0x00];
        for bits in DEPTHS {
            for r in rects {
                let (mut v, stride) = frame(bits);
                let mask = surface(&mut v, stride, bits).pixel_mask();
                let before = pixels(&mut v, stride, bits);
                let pad = padding(&v, stride, bits);
                let (fg, bg) = (0x00C0_FFEE & mask, 0x0012_3456 & mask);
                // Solid.
                assert!(surface(&mut v, stride, bits).fill(r, fg));
                let after = pixels(&mut v, stride, bits);
                let inside =
                    |x: i32, y: i32| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                for y in 0..23 {
                    for x in 0..37 {
                        let want = if inside(x as i32, y as i32) {
                            fg
                        } else {
                            before[y][x]
                        };
                        assert_eq!(after[y][x], want, "{bits} bits fill {r:?} at ({x},{y})");
                    }
                }
                // Patterned, the pattern anchored at (3, 5).
                assert!(surface(&mut v, stride, bits).pattern(r, pat, fg, bg, (3, 5)));
                let after = pixels(&mut v, stride, bits);
                for y in 0..23 {
                    for x in 0..37 {
                        let bit = pat[(y as i32 - 5).rem_euclid(8) as usize]
                            & (0x80 >> (x as i32 - 3).rem_euclid(8));
                        let want = if !inside(x as i32, y as i32) {
                            before[y][x]
                        } else if bit != 0 {
                            fg
                        } else {
                            bg
                        };
                        assert_eq!(after[y][x], want, "{bits} bits pattern {r:?} at ({x},{y})");
                    }
                }
                // Inverting twice gives the pattern back.
                let once = pixels(&mut v, stride, bits);
                assert!(surface(&mut v, stride, bits).invert(r));
                let inv = pixels(&mut v, stride, bits);
                for y in 0..23 {
                    for x in 0..37 {
                        let want = if inside(x as i32, y as i32) {
                            !once[y][x] & mask
                        } else {
                            once[y][x]
                        };
                        assert_eq!(inv[y][x], want, "{bits} bits invert {r:?}");
                    }
                }
                assert!(surface(&mut v, stride, bits).invert(r));
                assert_eq!(pixels(&mut v, stride, bits), once);
                assert_eq!(padding(&v, stride, bits), pad, "{bits} bits {r:?}: padding");
            }
            // Nothing to draw.
            let (mut v, stride) = frame(bits);
            let copy = v.clone();
            let mut s = surface(&mut v, stride, bits);
            assert!(!s.fill(Rect::new(40, 0, 5, 5), 1));
            assert!(!s.fill(Rect::new(5, 5, 0, 9), 1));
            assert!(!s.fill(Rect::new(5, 5, 4, -1), 1));
            assert!(!s.invert(Rect::new(0, 23, 10, 10)));
            assert!(!s.pattern(Rect::new(-9, 0, 9, 9), pat, 1, 0, (0, 0)));
            assert_eq!(v, copy);
        }
    }

    /// Overlapping copies in all four scroll directions and the diagonals
    /// behave like a copy through a temporary buffer.
    #[test]
    fn overlapping_copies_scroll_in_every_direction() {
        let moves = [
            (0, -3),
            (0, 3),
            (-4, 0),
            (4, 0),
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (5, 2),
            (-5, 2),
            (5, -2),
            (-5, -2),
            (0, 0),
            (30, 0),
            (0, 20),
        ];
        let dst_rects = [
            Rect::new(6, 4, 22, 13),
            Rect::new(0, 0, 37, 23),
            Rect::new(-3, -2, 20, 12),
            Rect::new(25, 15, 30, 30),
            Rect::new(9, 9, 1, 1),
        ];
        for bits in DEPTHS {
            for (dx, dy) in moves {
                for dst in dst_rects {
                    let (mut v, stride) = frame(bits);
                    let before = pixels(&mut v, stride, bits);
                    let pad = padding(&v, stride, bits);
                    let src = (dst.x - dx, dst.y - dy);
                    let drew = surface(&mut v, stride, bits).copy(src, dst);
                    let after = pixels(&mut v, stride, bits);
                    let mut any = false;
                    for y in 0..23i32 {
                        for x in 0..37i32 {
                            let in_dst =
                                x >= dst.x && x < dst.x + dst.w && y >= dst.y && y < dst.y + dst.h;
                            let (fx, fy) = (x - dx, y - dy);
                            let src_ok = (0..37).contains(&fx) && (0..23).contains(&fy);
                            let want = if in_dst && src_ok {
                                any = true;
                                before[fy as usize][fx as usize]
                            } else {
                                before[y as usize][x as usize]
                            };
                            assert_eq!(
                                after[y as usize][x as usize], want,
                                "{bits} bits move ({dx},{dy}) into {dst:?} at ({x},{y})"
                            );
                        }
                    }
                    assert_eq!(drew, any, "{bits} bits move ({dx},{dy}) into {dst:?}");
                    assert_eq!(padding(&v, stride, bits), pad);
                }
            }
        }
    }

    /// Several pieces of one clipped copy move as through a temporary
    /// buffer, even where one piece's destination is another's source.
    #[test]
    fn several_pieces_copy_as_if_through_a_temporary_buffer() {
        for bits in DEPTHS {
            for (dx, dy) in [(4, 0), (-4, 0), (0, 3), (0, -3), (5, 2), (-6, -1)] {
                let pieces = [
                    Rect::new(2, 2, 10, 6),
                    Rect::new(12, 2, 9, 6),
                    Rect::new(2, 8, 19, 5),
                    Rect::new(30, 15, 20, 20),
                ];
                let (mut v, stride) = frame(bits);
                let before = pixels(&mut v, stride, bits);
                let pad = padding(&v, stride, bits);
                assert!(surface(&mut v, stride, bits).copy_many((dx, dy), &pieces));
                let after = pixels(&mut v, stride, bits);
                for y in 0..23i32 {
                    for x in 0..37i32 {
                        let in_piece = pieces
                            .iter()
                            .any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
                        let (fx, fy) = (x - dx, y - dy);
                        let src_ok = (0..37).contains(&fx) && (0..23).contains(&fy);
                        let want = if in_piece && src_ok {
                            before[fy as usize][fx as usize]
                        } else {
                            before[y as usize][x as usize]
                        };
                        assert_eq!(
                            after[y as usize][x as usize], want,
                            "{bits} bits move ({dx},{dy}) at ({x},{y})"
                        );
                    }
                }
                assert_eq!(padding(&v, stride, bits), pad);
            }
            let (mut v, stride) = frame(bits);
            let copy = v.clone();
            assert!(!surface(&mut v, stride, bits).copy_many((1, 1), &[]));
            assert!(!surface(&mut v, stride, bits)
                .copy_many((1, 1), &[Rect::new(50, 50, 4, 4), Rect::new(-9, -9, 3, 3)]));
            assert_eq!(v, copy);
        }
    }

    #[test]
    fn a_surface_that_does_not_fit_its_memory_draws_nothing() {
        let mut v = vec![0u8; 100];
        let mut s = Surface {
            vram: &mut v,
            width: 37,
            height: 23,
            stride: 40,
            bits: 8,
        };
        assert!(!s.valid());
        assert!(!s.fill(Rect::new(0, 0, 5, 5), 1));
        assert!(!s.copy((0, 0), Rect::new(1, 1, 5, 5)));
        assert!(!s.invert(Rect::new(0, 0, 5, 5)));
        let mut s = Surface {
            vram: &mut v,
            width: 10,
            height: 10,
            stride: 10,
            bits: 3,
        };
        assert!(!s.valid());
        assert!(!s.fill(Rect::new(0, 0, 5, 5), 1));
        assert!(v.iter().all(|&b| b == 0));
    }

    #[test]
    fn rectangles_intersect_and_contain() {
        let a = Rect::from_edges(10, 20, 30, 60);
        assert_eq!(a, Rect::new(20, 10, 40, 20));
        assert_eq!(
            a.intersect(&Rect::new(0, 0, 25, 15)),
            Rect::new(20, 10, 5, 5)
        );
        assert!(a.intersect(&Rect::new(70, 0, 5, 50)).is_empty());
        assert!(a.intersects(&Rect::new(59, 29, 5, 5)));
        assert!(!a.intersects(&Rect::new(60, 29, 5, 5)));
        assert!(a.contains(&Rect::new(20, 10, 40, 20)));
        assert!(!a.contains(&Rect::new(19, 10, 40, 20)));
        assert!(a.contains(&Rect::new(0, 0, 0, 0)), "an empty rectangle");
        assert_eq!(a.offset(-20, -10), Rect::new(0, 0, 40, 20));
    }
}
