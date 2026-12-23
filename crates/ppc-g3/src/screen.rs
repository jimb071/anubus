//! Reading Open Firmware's text console back from the frame buffer.
//!
//! The firmware draws its terminal with `fb8` routines: 6 x 11 pixel cells,
//! one byte per glyph row (most significant bit left), glyphs for the
//! characters from space up. The font is not stored in the ROM in this
//! form; the firmware builds it in RAM, so it is found there by the bitmap
//! of its capital A.

/// Cell size of the firmware font.
pub const CELL_W: usize = 6;
pub const CELL_H: usize = 11;
/// Glyphs in the font (characters `0x20`..`0xFE`).
pub const GLYPHS: usize = 0xDF;

/// The glyph of `A` in the Open Firmware 2.0f1 console font.
const GLYPH_A: [u8; CELL_H] = [
    0x00, 0x00, 0x70, 0x88, 0x88, 0xF8, 0x88, 0x88, 0x88, 0x00, 0x00,
];

/// Find the console font in guest RAM: the offset of the glyph of the space
/// character (`GLYPHS * CELL_H` bytes follow).
pub fn find_font(ram: &[u8]) -> Option<usize> {
    let back = (b'A' - b' ') as usize * CELL_H;
    let mut from = back;
    while let Some(i) = ram.get(from..)?.windows(CELL_H).position(|w| w == GLYPH_A) {
        let start = from + i - back;
        // The space before it must be blank and the table must fit.
        if start + GLYPHS * CELL_H <= ram.len()
            && ram[start..start + CELL_H].iter().all(|b| *b == 0)
        {
            return Some(start);
        }
        from += i + 1;
    }
    None
}

/// Recognise the text of an 8-bit picture drawn with `font` (the bytes
/// [`find_font`] points at). `pixel(x, y)` returns the palette index. The
/// cell grid's origin is not known in advance (the firmware centres or
/// offsets its window), so every origin within one cell is tried and the one
/// that recognises the most characters wins. Unrecognised cells become
/// spaces; trailing blank lines and spaces are dropped.
pub fn read_text(
    width: usize,
    height: usize,
    font: &[u8],
    pixel: impl Fn(usize, usize) -> u8,
) -> String {
    if font.len() < GLYPHS * CELL_H || width < CELL_W || height < CELL_H {
        return String::new();
    }
    // The background is the most common index.
    let mut counts = [0usize; 256];
    for y in (0..height).step_by(3) {
        for x in (0..width).step_by(3) {
            counts[usize::from(pixel(x, y))] += 1;
        }
    }
    let bg = (0..256).max_by_key(|i| counts[*i]).unwrap_or(0) as u8;
    let ink: Vec<bool> = (0..width * height)
        .map(|i| pixel(i % width, i / width) != bg)
        .collect();
    let glyphs: std::collections::HashMap<[u8; CELL_H], u8> = (1..GLYPHS)
        .rev()
        .map(|g| {
            let mut k = [0u8; CELL_H];
            k.copy_from_slice(&font[g * CELL_H..(g + 1) * CELL_H]);
            (k, 0x20 + g as u8)
        })
        .filter(|(k, _)| k.iter().any(|b| *b != 0))
        .collect();
    let cell = |x0: usize, y0: usize| {
        let mut k = [0u8; CELL_H];
        for (r, row) in k.iter_mut().enumerate() {
            for c in 0..CELL_W {
                if ink[(y0 + r) * width + x0 + c] {
                    *row |= 0x80 >> c;
                }
            }
        }
        k
    };
    let grid = |ox: usize, oy: usize| {
        let mut lines = Vec::new();
        let mut hits = 0usize;
        let mut y = oy;
        while y + CELL_H <= height {
            let mut line = String::new();
            let mut x = ox;
            while x + CELL_W <= width {
                match glyphs.get(&cell(x, y)) {
                    Some(ch) if ch.is_ascii() => {
                        hits += 1;
                        line.push(*ch as char);
                    }
                    _ => line.push(' '),
                }
                x += CELL_W;
            }
            lines.push(line.trim_end().to_string());
            y += CELL_H;
        }
        (hits, lines)
    };
    let mut best = (0usize, Vec::new());
    for oy in 0..CELL_H {
        for ox in 0..CELL_W {
            let g = grid(ox, oy);
            if g.0 > best.0 {
                best = g;
            }
        }
    }
    let mut lines = best.1;
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font whose glyph for character c is a distinct pattern.
    fn test_font() -> Vec<u8> {
        let mut f = vec![0u8; GLYPHS * CELL_H];
        for g in 1..GLYPHS {
            // Rows 0 and 1 spell the glyph number in six-bit rows.
            f[g * CELL_H] = ((g & 0x3F) as u8) << 2;
            f[g * CELL_H + 1] = ((g >> 6) as u8) << 3 | 0x04;
            for r in 2..CELL_H {
                f[g * CELL_H + r] = ((r * 13) as u8) << 2;
            }
        }
        let a = (b'A' - b' ') as usize * CELL_H;
        f[a..a + CELL_H].copy_from_slice(&GLYPH_A);
        f
    }

    #[test]
    fn the_font_is_found_by_its_capital_a() {
        let font = test_font();
        let mut ram = vec![0x55u8; 0x3000];
        ram[0x1234..0x1234 + font.len()].copy_from_slice(&font);
        assert_eq!(find_font(&ram), Some(0x1234));
        assert_eq!(find_font(&vec![0u8; 0x3000]), None);
    }

    #[test]
    fn text_drawn_at_an_offset_is_read_back() {
        let font = test_font();
        let (w, h) = (200usize, 60usize);
        let mut px = vec![0xFFu8; w * h];
        let (ox, oy) = (3, 7);
        for (row, text) in ["0 > dev / ls", " ok"].iter().enumerate() {
            for (col, ch) in text.bytes().enumerate() {
                let g = (ch - 0x20) as usize * CELL_H;
                for r in 0..CELL_H {
                    for c in 0..CELL_W {
                        if font[g + r] & (0x80 >> c) != 0 {
                            px[(oy + row * CELL_H + r) * w + ox + col * CELL_W + c] = 0;
                        }
                    }
                }
            }
        }
        let text = read_text(w, h, &font, |x, y| px[y * w + x]);
        assert_eq!(text, "0 > dev / ls\n ok");
    }
}
