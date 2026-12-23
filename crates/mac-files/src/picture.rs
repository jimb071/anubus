//! Classic Mac pictures decoded to RGBA: icons (`ICON`, `ICN#`, `ics#`,
//! `icl4`, `icl8`, `ics4`, `ics8`, `SICN`, `cicn`), MacPaint documents and
//! PICT (version 1 and 2), for the disk manager's previews and PNG export.
//!
//! Colour icons use the system's standard palettes (the 4-bit and 8-bit
//! `clut`s); `icl`/`ics` icons take their mask from the `ICN#`/`ics#` of the
//! same ID. PICT is drawn as far as its bitmaps go: BitsRect, BitsRgn,
//! PackBitsRect, PackBitsRgn (1, 2, 4 and 8 bits a pixel, with their colour
//! tables) and DirectBitsRect/Rgn (16 and 32 bits, every packing type).
//! Lines, shapes, text, patterns and QuickTime-compressed images are
//! stepped over by their documented lengths and counted in a note.

use crate::resource::Resource;

/// An RGBA picture (not premultiplied).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub px: Vec<[u8; 4]>,
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

impl Picture {
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Picture {
        Picture {
            width,
            height,
            px: vec![fill; width as usize * height as usize],
        }
    }

    fn set(&mut self, x: i64, y: i64, c: [u8; 4]) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            let i = y as usize * self.width as usize + x as usize;
            self.px[i] = c;
        }
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        self.px[y as usize * self.width as usize + x as usize]
    }

    /// As a PNG file.
    pub fn png(&self) -> Vec<u8> {
        mac_core::image::encode_rgba_png(self.width, self.height, &self.px)
    }
}

// ---------------------------------------------------------------------------
// Palettes.

/// The standard 8-bit palette: a 6x6x6 cube from white (0) down, then
/// ramps of red, green, blue and grey (eleven steps, the cube's levels left
/// out), black at 255.
pub fn clut8(i: u8) -> [u8; 4] {
    const RAMP: [u8; 10] = [0xEE, 0xDD, 0xBB, 0xAA, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    let i = usize::from(i);
    let [r, g, b] = match i {
        0..=214 => {
            let level = |n: usize| (5 - n) as u8 * 0x33;
            [level(i / 36), level(i / 6 % 6), level(i % 6)]
        }
        215..=224 => [RAMP[i - 215], 0, 0],
        225..=234 => [0, RAMP[i - 225], 0],
        235..=244 => [0, 0, RAMP[i - 235]],
        245..=254 => [RAMP[i - 245]; 3],
        _ => [0, 0, 0],
    };
    [r, g, b, 255]
}

/// The standard 4-bit palette.
pub fn clut4(i: u8) -> [u8; 4] {
    const C: [[u8; 3]; 16] = [
        [0xFF, 0xFF, 0xFF],
        [0xFC, 0xF3, 0x05],
        [0xFF, 0x64, 0x02],
        [0xDD, 0x08, 0x06],
        [0xF2, 0x08, 0x84],
        [0x46, 0x00, 0xA5],
        [0x00, 0x00, 0xD4],
        [0x02, 0xAB, 0xEA],
        [0x1F, 0xB7, 0x14],
        [0x00, 0x64, 0x11],
        [0x56, 0x2C, 0x05],
        [0x90, 0x71, 0x3A],
        [0xC0, 0xC0, 0xC0],
        [0x80, 0x80, 0x80],
        [0x40, 0x40, 0x40],
        [0x00, 0x00, 0x00],
    ];
    let [r, g, b] = C[usize::from(i & 15)];
    [r, g, b, 255]
}

/// The standard 2-bit palette: white, light grey, dark grey, black.
pub fn clut2(i: u8) -> [u8; 4] {
    let v = [0xFF, 0xAA, 0x55, 0x00][usize::from(i & 3)];
    [v, v, v, 255]
}

/// Pixel `x` of a row of `depth`-bit pixels, high bits first.
fn pixel(row: &[u8], x: usize, depth: usize) -> u8 {
    let bit = x * depth;
    let byte = row.get(bit / 8).copied().unwrap_or(0);
    let shift = 8 - depth - bit % 8;
    (byte >> shift) & ((1u16 << depth) - 1) as u8
}

// ---------------------------------------------------------------------------
// Icons.

/// A 1-bit image (`w` wide, rows of `w/8` bytes), black on white, with an
/// optional mask (clear where the mask is 0).
pub fn bitmap(data: &[u8], w: usize, h: usize, mask: Option<&[u8]>) -> Option<Picture> {
    let rb = w.div_ceil(8);
    if data.len() < rb * h {
        return None;
    }
    let mut p = Picture::new(w as u32, h as u32, WHITE);
    for y in 0..h {
        for x in 0..w {
            let on = pixel(&data[y * rb..], x, 1) == 1;
            let shown = mask.is_none_or(|m| m.len() >= rb * h && pixel(&m[y * rb..], x, 1) == 1);
            let c = if !shown {
                CLEAR
            } else if on {
                BLACK
            } else {
                WHITE
            };
            p.set(x as i64, y as i64, c);
        }
    }
    Some(p)
}

fn indexed(
    data: &[u8],
    w: usize,
    h: usize,
    depth: usize,
    mask: Option<&[u8]>,
    color: impl Fn(u8) -> [u8; 4],
) -> Option<Picture> {
    let rb = (w * depth).div_ceil(8);
    if data.len() < rb * h {
        return None;
    }
    let mrb = w.div_ceil(8);
    let mut p = Picture::new(w as u32, h as u32, WHITE);
    for y in 0..h {
        for x in 0..w {
            let shown = mask.is_none_or(|m| m.len() >= mrb * h && pixel(&m[y * mrb..], x, 1) == 1);
            let c = if shown {
                color(pixel(&data[y * rb..], x, depth))
            } else {
                CLEAR
            };
            p.set(x as i64, y as i64, c);
        }
    }
    Some(p)
}

/// The resource types [`resource_picture`] draws.
pub const PICTURE_TYPES: [&[u8; 4]; 11] = [
    b"ICON", b"ICN#", b"ics#", b"icl4", b"icl8", b"ics4", b"ics8", b"SICN", b"cicn", b"PICT",
    b"PNTG",
];

/// A picture of resource `r` (`all` the fork's resources, for masks), with
/// a note when part of it couldn't be drawn; `None` for types that aren't
/// pictures.
pub fn resource_picture(
    r: &Resource,
    all: &[Resource],
) -> Option<Result<(Picture, Option<String>), String>> {
    let mask_of = |kind: &[u8; 4], len: usize| {
        all.iter()
            .find(|m| &m.kind == kind && m.id == r.id)
            .and_then(|m| m.data.get(len..len * 2))
    };
    if !PICTURE_TYPES.contains(&&r.kind) {
        return None;
    }
    if let Some((dcmp, size)) = r.compressed() {
        return Some(Err(format!(
            "compressed (System 7 'dcmp' {dcmp}, {size} bytes unpacked), not decoded here"
        )));
    }
    let d = &r.data;
    let short = || {
        Err::<(Picture, Option<String>), String>(format!(
            "the '{}' resource is too short",
            r.kind_text()
        ))
    };
    let done = |p: Option<Picture>| Some(p.map(|p| (p, None)).map_or_else(short, Ok));
    match &r.kind {
        b"ICON" => done(bitmap(d, 32, 32, None)),
        b"ICN#" => done(bitmap(d, 32, 32, d.get(128..256))),
        b"ics#" => done(bitmap(d, 16, 16, d.get(32..64))),
        b"SICN" => done(bitmap(d, 16, 16, None)),
        b"icl4" => done(indexed(d, 32, 32, 4, mask_of(b"ICN#", 128), clut4)),
        b"icl8" => done(indexed(d, 32, 32, 8, mask_of(b"ICN#", 128), clut8)),
        b"ics4" => done(indexed(d, 16, 16, 4, mask_of(b"ics#", 32), clut4)),
        b"ics8" => done(indexed(d, 16, 16, 8, mask_of(b"ics#", 32), clut8)),
        b"cicn" => Some(
            cicn(d)
                .ok_or_else(|| "the 'cicn' resource is damaged".to_string())
                .map(|p| (p, None)),
        ),
        b"PICT" => Some(pict(d)),
        // A MacPaint document kept as a resource (no 512-byte header).
        b"PNTG" => Some(
            macpaint(d)
                .map(|p| (p, None))
                .ok_or_else(|| "the 'PNTG' resource is not MacPaint data".to_string()),
        ),
        _ => None,
    }
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn rect(b: &[u8], o: usize) -> Option<[i64; 4]> {
    Some([
        i64::from(be16(b, o)? as i16),
        i64::from(be16(b, o + 2)? as i16),
        i64::from(be16(b, o + 4)? as i16),
        i64::from(be16(b, o + 6)? as i16),
    ])
}

/// A colour table: (ctFlags, entries by value).
fn color_table(b: &[u8], at: usize) -> Option<(Vec<[u8; 4]>, usize)> {
    let flags = be16(b, at + 4)?;
    let size = usize::from(be16(b, at + 6)?) + 1;
    let mut table = vec![BLACK; 256];
    for i in 0..size {
        let e = at + 8 + 8 * i;
        // A device table (high bit of ctFlags) is in order; else by value.
        let index = if flags & 0x8000 != 0 {
            i
        } else {
            usize::from(be16(b, e)?) & 255
        };
        let c = |o: usize| be16(b, e + o).map(|v| (v >> 8) as u8);
        table[index] = [c(2)?, c(4)?, c(6)?, 255];
    }
    Some((table, 8 + 8 * size))
}

/// A colour icon: PixMap, mask and 1-bit BitMaps, their bits, the colour
/// table, then the pixels.
pub fn cicn(d: &[u8]) -> Option<Picture> {
    let rb = usize::from(be16(d, 4)? & 0x3FFF);
    let [top, left, bottom, right] = rect(d, 6)?;
    let (w, h) = ((right - left) as usize, (bottom - top) as usize);
    let depth = usize::from(be16(d, 32)?);
    let mask_rb = usize::from(be16(d, 54)?);
    let bmap_rb = usize::from(be16(d, 68)?);
    let mask_at = 82;
    let bmap_at = mask_at + mask_rb * h;
    let ct_at = bmap_at + bmap_rb * h;
    let (table, ct_len) = color_table(d, ct_at)?;
    let px_at = ct_at + ct_len;
    let pixels = d.get(px_at..px_at + rb * h)?;
    let mask = d.get(mask_at..mask_at + mask_rb * h)?;
    if !matches!(depth, 1 | 2 | 4 | 8) || w == 0 || h == 0 {
        return None;
    }
    let mut p = Picture::new(w as u32, h as u32, CLEAR);
    for y in 0..h {
        for x in 0..w {
            if mask_rb > 0 && pixel(&mask[y * mask_rb..], x, 1) == 0 {
                continue;
            }
            let v = pixel(&pixels[y * rb..], x, depth);
            p.set(x as i64, y as i64, table[usize::from(v)]);
        }
    }
    Some(p)
}

// ---------------------------------------------------------------------------
// PackBits and MacPaint.

/// Unpack PackBits from `src` until `want` bytes come out; returns them and
/// how much of `src` was used.
pub fn unpack_bits(src: &[u8], want: usize) -> Option<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(want);
    let mut i = 0;
    while out.len() < want {
        let n = *src.get(i)? as i8;
        i += 1;
        if n >= 0 {
            let len = n as usize + 1;
            out.extend_from_slice(src.get(i..i + len)?);
            i += len;
        } else if n != -128 {
            let len = 1 - n as isize;
            out.extend(std::iter::repeat_n(*src.get(i)?, len as usize));
            i += 1;
        }
    }
    out.truncate(want);
    Some((out, i))
}

/// PackBits over 16-bit units (DirectBits packing type 3).
fn unpack_bits16(src: &[u8], want: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(want);
    let mut i = 0;
    while out.len() < want && i < src.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let len = (n as usize + 1) * 2;
            out.extend_from_slice(src.get(i..i + len)?);
            i += len;
        } else if n != -128 {
            let unit = src.get(i..i + 2)?;
            for _ in 0..(1 - n as isize) {
                out.extend_from_slice(unit);
            }
            i += 2;
        }
    }
    out.resize(want, 0);
    Some(out)
}

/// A MacPaint document's data fork: 576 x 720, 1 bit, each 72-byte row
/// PackBits-packed, after a 512-byte header (version and patterns) or, as
/// some tools write it, without one.
pub fn macpaint(data: &[u8]) -> Option<Picture> {
    const ROW: usize = 72;
    const ROWS: usize = 720;
    for start in [512, 0] {
        let Some(src) = data.get(start..) else {
            continue;
        };
        if let Some((bits, _)) = unpack_bits(src, ROW * ROWS) {
            return bitmap(&bits, 576, ROWS, None);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// PICT.

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        let v = be16(self.b, self.at)?;
        self.at += 2;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let v = be32(self.b, self.at)?;
        self.at += 4;
        Some(v)
    }
    fn rect(&mut self) -> Option<[i64; 4]> {
        let r = rect(self.b, self.at)?;
        self.at += 8;
        Some(r)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        if self.at + n > self.b.len() {
            return None;
        }
        self.at += n;
        Some(())
    }
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    /// A region or polygon: its 2-byte size counts itself.
    fn sized(&mut self) -> Option<()> {
        let n = usize::from(self.u16()?);
        self.skip(n.saturating_sub(2))
    }
}

/// The pixel map of a bits opcode.
struct PixMap {
    rb: usize,
    bounds: [i64; 4],
    pack_type: u16,
    depth: usize,
    cmp_count: usize,
    table: Vec<[u8; 4]>,
}

/// Rows of pixels: packed (PackBits with a byte count, or a word count
/// past 250 bytes a row) or not (fewer than 8 bytes a row).
fn rows(r: &mut Reader<'_>, pm: &PixMap, packed: bool, direct: bool) -> Option<Vec<Vec<u8>>> {
    let h = (pm.bounds[2] - pm.bounds[0]).max(0) as usize;
    let w = (pm.bounds[3] - pm.bounds[1]).max(0) as usize;
    let mut out = Vec::with_capacity(h);
    for _ in 0..h {
        if !packed || pm.rb < 8 || (direct && pm.pack_type == 1) {
            out.push(r.bytes(pm.rb)?.to_vec());
            continue;
        }
        if direct && pm.pack_type == 2 {
            // 32 bits without their pad byte, not packed.
            out.push(r.bytes(w * 3)?.to_vec());
            continue;
        }
        let count = if pm.rb > 250 {
            usize::from(r.u16()?)
        } else {
            usize::from(r.u8()?)
        };
        let src = r.bytes(count)?;
        let row = if direct && pm.depth == 16 {
            unpack_bits16(src, pm.rb)?
        } else if direct && pm.depth == 32 {
            unpack_bits(src, w * pm.cmp_count)
                .map(|x| x.0)
                .unwrap_or_default()
        } else {
            unpack_bits(src, pm.rb).map(|x| x.0)?
        };
        out.push(row);
    }
    Some(out)
}

/// The colour of pixel `x` of a row.
fn color_at(pm: &PixMap, row: &[u8], x: usize, direct: bool) -> [u8; 4] {
    if direct {
        let w = (pm.bounds[3] - pm.bounds[1]).max(0) as usize;
        return match pm.depth {
            16 => {
                let v = u16::from_be_bytes([
                    *row.get(2 * x).unwrap_or(&0),
                    *row.get(2 * x + 1).unwrap_or(&0),
                ]);
                let five = |s: u16| (((v >> s) & 31) * 255 / 31) as u8;
                [five(10), five(5), five(0), 255]
            }
            _ if pm.pack_type == 2 => [
                row.get(3 * x).copied().unwrap_or(0),
                row.get(3 * x + 1).copied().unwrap_or(0),
                row.get(3 * x + 2).copied().unwrap_or(0),
                255,
            ],
            _ if pm.pack_type == 1 || pm.rb < 8 => [
                row.get(4 * x + 1).copied().unwrap_or(0),
                row.get(4 * x + 2).copied().unwrap_or(0),
                row.get(4 * x + 3).copied().unwrap_or(0),
                255,
            ],
            _ => {
                // Planes: alpha (with 4 components), red, green, blue.
                let skip = if pm.cmp_count >= 4 { w } else { 0 };
                let c = |plane: usize| row.get(skip + plane * w + x).copied().unwrap_or(0);
                [c(0), c(1), c(2), 255]
            }
        };
    }
    let v = pixel(row, x, pm.depth);
    if pm.table.is_empty() {
        if v == 1 {
            BLACK
        } else {
            WHITE
        }
    } else {
        pm.table[usize::from(v)]
    }
}

/// Draw rows of a pixel map from `src` to `dst` (nearest neighbour).
fn draw(
    canvas: &mut Picture,
    origin: (i64, i64),
    pm: &PixMap,
    rows: &[Vec<u8>],
    src: [i64; 4],
    dst: [i64; 4],
    direct: bool,
) {
    let (sw, sh) = (src[3] - src[1], src[2] - src[0]);
    let (dw, dh) = (dst[3] - dst[1], dst[2] - dst[0]);
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return;
    }
    for dy in 0..dh {
        let sy = src[0] + dy * sh / dh - pm.bounds[0];
        let Some(row) = usize::try_from(sy).ok().and_then(|y| rows.get(y)) else {
            continue;
        };
        for dx in 0..dw {
            let sx = src[1] + dx * sw / dw - pm.bounds[1];
            if sx < 0 {
                continue;
            }
            let c = color_at(pm, row, sx as usize, direct);
            canvas.set(dst[1] + dx - origin.1, dst[0] + dy - origin.0, c);
        }
    }
}

fn pixmap_fields(r: &mut Reader<'_>, rb: u16, with_table: bool) -> Option<PixMap> {
    let bounds = r.rect()?;
    if rb & 0x8000 == 0 {
        return Some(PixMap {
            rb: usize::from(rb & 0x3FFF),
            bounds,
            pack_type: 0,
            depth: 1,
            cmp_count: 1,
            table: Vec::new(),
        });
    }
    let _version = r.u16()?;
    let pack_type = r.u16()?;
    r.skip(4 + 4 + 4 + 2)?; // packSize, hRes, vRes, pixelType
    let depth = usize::from(r.u16()?);
    let cmp_count = usize::from(r.u16()?);
    r.skip(2 + 4 + 4 + 4)?; // cmpSize, planeBytes, pmTable, pmReserved
    let table = if with_table {
        let (t, len) = color_table(r.b, r.at)?;
        r.skip(len)?;
        t
    } else {
        Vec::new()
    };
    Some(PixMap {
        rb: usize::from(rb & 0x3FFF),
        bounds,
        pack_type,
        depth,
        cmp_count,
        table,
    })
}

/// A PICT (a `PICT` resource, or a PICT file's data fork with or without
/// its 512-byte header), drawn as far as its bitmaps go.
pub fn pict(data: &[u8]) -> Result<(Picture, Option<String>), String> {
    for start in [0usize, 512] {
        let Some(b) = data.get(start..) else {
            continue;
        };
        let v1 = b.get(10..12) == Some(&[0x11, 0x01]);
        let v2 = b.get(10..14) == Some(&[0x00, 0x11, 0x02, 0xFF]);
        if v1 || v2 {
            return pict_body(b, v2);
        }
    }
    Err("not a PICT (no version 1 or 2 marker)".into())
}

fn pict_body(b: &[u8], v2: bool) -> Result<(Picture, Option<String>), String> {
    let frame = rect(b, 2).ok_or("the PICT is too short")?;
    let (w, h) = (frame[3] - frame[1], frame[2] - frame[0]);
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err(format!("the PICT frame is {w} x {h}"));
    }
    let mut canvas = Picture::new(w as u32, h as u32, WHITE);
    let origin = (frame[0], frame[1]);
    let mut r = Reader { b, at: 10 };
    let mut skipped = 0usize;
    let mut bitmaps = 0usize;
    let mut quicktime = false;
    let mut damaged = false;
    for _ in 0..1_000_000 {
        if v2 && r.at % 2 == 1 {
            r.at += 1;
        }
        let op = if v2 { r.u16() } else { r.u8().map(u16::from) };
        let Some(op) = op else {
            damaged = true;
            break;
        };
        // The end: 0x00FF in a version 2 picture, the byte 0xFF in a
        // version 1 one (read into the same value).
        if op == 0x00FF {
            break;
        }
        let ok = (|| -> Option<()> {
            match op {
                0x0000
                | 0x0017..=0x0019
                | 0x001C
                | 0x001E
                | 0x0038..=0x003F
                | 0x0048..=0x004F
                | 0x0058..=0x005F
                | 0x0068..=0x006F
                | 0x0078..=0x007F
                | 0x0088..=0x008F
                | 0x00B0..=0x00CF
                | 0x8000..=0x80FF => {
                    if (0x38..=0x8F).contains(&op) {
                        skipped += 1;
                    }
                }
                0x0001 => r.sized()?,
                0x0002 | 0x0009 | 0x000A | 0x0010 => r.skip(8)?,
                0x0003 | 0x0005 | 0x0008 | 0x000D | 0x0015 | 0x0016 | 0x0023 | 0x00A0 => {
                    r.skip(2)?
                }
                0x0004 => r.skip(1)?,
                0x0006 | 0x0007 | 0x000B | 0x000C | 0x000E | 0x000F | 0x0021 => {
                    if op == 0x0021 {
                        skipped += 1;
                    }
                    r.skip(4)?
                }
                0x0011 => r.skip(if v2 { 2 } else { 1 })?,
                0x0012..=0x0014 => {
                    let kind = r.u16()?;
                    r.skip(8)?;
                    match kind {
                        1 => {
                            let rb = r.u16()?;
                            let pm = pixmap_fields(&mut r, rb | 0x8000, true)?;
                            rows(&mut r, &pm, true, false)?;
                        }
                        2 => r.skip(6)?,
                        _ => {}
                    }
                }
                0x001A | 0x001B | 0x001D | 0x001F => r.skip(6)?,
                0x0020 => {
                    skipped += 1;
                    r.skip(8)?
                }
                0x0022 => {
                    skipped += 1;
                    r.skip(6)?
                }
                0x0024..=0x0027
                | 0x002C..=0x002F
                | 0x0092..=0x0097
                | 0x009C..=0x009F
                | 0x00A2..=0x00AF => {
                    let n = usize::from(r.u16()?);
                    r.skip(n)?
                }
                0x0028 => {
                    skipped += 1;
                    r.skip(4)?;
                    let n = usize::from(r.u8()?);
                    r.skip(n)?
                }
                0x0029 | 0x002A => {
                    skipped += 1;
                    r.skip(1)?;
                    let n = usize::from(r.u8()?);
                    r.skip(n)?
                }
                0x002B => {
                    skipped += 1;
                    r.skip(2)?;
                    let n = usize::from(r.u8()?);
                    r.skip(n)?
                }
                0x0030..=0x0037 | 0x0040..=0x0047 | 0x0050..=0x0057 => {
                    skipped += 1;
                    r.skip(8)?
                }
                0x0060..=0x0067 => {
                    skipped += 1;
                    r.skip(12)?
                }
                0x0070..=0x0077 | 0x0080..=0x0087 => {
                    skipped += 1;
                    r.sized()?
                }
                0x0090 | 0x0091 | 0x0098 | 0x0099 => {
                    let rb = r.u16()?;
                    let pm = pixmap_fields(&mut r, rb, true)?;
                    let src = r.rect()?;
                    let dst = r.rect()?;
                    r.skip(2)?; // mode
                    if op & 1 == 1 {
                        r.sized()?; // mask region
                    }
                    let rows = rows(&mut r, &pm, op >= 0x98, false)?;
                    draw(&mut canvas, origin, &pm, &rows, src, dst, false);
                    bitmaps += 1;
                }
                0x009A | 0x009B => {
                    r.skip(4)?; // baseAddr
                    let rb = r.u16()?;
                    let mut pm = pixmap_fields(&mut r, rb | 0x8000, false)?;
                    if pm.pack_type == 0 {
                        pm.pack_type = if pm.depth == 16 { 3 } else { 4 };
                    }
                    let src = r.rect()?;
                    let dst = r.rect()?;
                    r.skip(2)?;
                    if op == 0x9B {
                        r.sized()?;
                    }
                    let rows = rows(&mut r, &pm, true, true)?;
                    draw(&mut canvas, origin, &pm, &rows, src, dst, true);
                    bitmaps += 1;
                }
                0x00A1 => {
                    r.skip(2)?;
                    let n = usize::from(r.u16()?);
                    r.skip(n)?
                }
                0x00D0..=0x00FE | 0x8100..=0xFFFF => {
                    if op == 0x8200 || op == 0x8201 {
                        quicktime = true;
                    }
                    let n = r.u32()? as usize;
                    r.skip(n)?
                }
                0x0100..=0x7FFF => r.skip(usize::from(op >> 8) * 2)?,
                _ => return None,
            }
            Some(())
        })();
        if ok.is_none() {
            damaged = true;
            break;
        }
    }
    let mut notes = Vec::new();
    if skipped > 0 {
        notes.push(format!(
            "{skipped} drawing operation(s) (lines, shapes, text) not shown"
        ));
    }
    if quicktime {
        notes.push("a QuickTime-compressed image is not shown".to_string());
    }
    if damaged {
        notes.push("the picture ends early or is damaged".to_string());
    }
    if bitmaps == 0 && skipped == 0 && quicktime {
        return Err("only a QuickTime-compressed image, which isn't decoded".into());
    }
    Ok((canvas, (!notes.is_empty()).then(|| notes.join("; "))))
}

/// A whole-file picture: a MacPaint document (`PNTG`, `.mac`, `.pntg`) or
/// a PICT file (`PICT`, `.pict`, `.pct`).
pub fn file_picture(
    name: &str,
    file_type: &[u8; 4],
    data: &[u8],
) -> Option<Result<(Picture, Option<String>), String>> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if file_type == b"PNTG" || ext == "pntg" || ext == "mac" {
        return Some(
            macpaint(data)
                .map(|p| (p, None))
                .ok_or_else(|| "not a MacPaint document".to_string()),
        );
    }
    if file_type == b"PICT" || ext == "pict" || ext == "pct" {
        return Some(pict(data));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(row: &[u8]) -> Vec<u8> {
        // Literal runs only (enough for the decoder).
        let mut out = Vec::new();
        for c in row.chunks(128) {
            out.push((c.len() - 1) as u8);
            out.extend_from_slice(c);
        }
        out
    }

    #[test]
    fn palettes_are_the_system_s() {
        assert_eq!(clut8(0), WHITE);
        assert_eq!(clut8(255), BLACK);
        assert_eq!(clut8(35), [0xFF, 0x00, 0x00, 255], "the cube's red");
        assert_eq!(clut8(215), [0xEE, 0, 0, 255]);
        assert_eq!(clut8(254), [0x11, 0x11, 0x11, 255]);
        assert_eq!(clut4(15), BLACK);
        assert_eq!(clut4(3), [0xDD, 0x08, 0x06, 255]);
    }

    #[test]
    fn packbits_runs_and_literals() {
        // 3 literals, a run of 4, a no-op, 1 literal.
        let src = [2, 1, 2, 3, 0xFD, 9, 0x80, 0, 7];
        assert_eq!(
            unpack_bits(&src, 8).unwrap(),
            (vec![1, 2, 3, 9, 9, 9, 9, 7], 9)
        );
        assert!(unpack_bits(&[5, 1], 6).is_none());
    }

    #[test]
    fn icons_with_masks() {
        // ICN#: a black square in the top-left, masked to the left half.
        let mut icn = vec![0u8; 256];
        icn[0] = 0xF0;
        for row in 0..32 {
            icn[128 + row * 4] = 0xFF;
            icn[128 + row * 4 + 1] = 0xFF;
        }
        let r = |kind: &[u8; 4], data: Vec<u8>| Resource {
            kind: *kind,
            id: 128,
            name: None,
            attrs: 0,
            data,
        };
        let all = vec![
            r(b"ICN#", icn.clone()),
            r(b"icl8", vec![35; 1024]),
            r(b"icl4", vec![0x3F; 512]),
        ];
        let (p, _) = resource_picture(&all[0], &all).unwrap().unwrap();
        assert_eq!(
            (p.get(0, 0), p.get(4, 0), p.get(20, 0)),
            (BLACK, WHITE, CLEAR)
        );
        let (p, _) = resource_picture(&all[1], &all).unwrap().unwrap();
        assert_eq!(
            (p.get(0, 5), p.get(31, 5)),
            ([0xFF, 0, 0, 255], CLEAR),
            "icl8 masked by ICN#"
        );
        let (p, _) = resource_picture(&all[2], &all).unwrap().unwrap();
        assert_eq!((p.get(0, 0), p.get(1, 0)), ([0xDD, 8, 6, 255], BLACK));
        assert!(resource_picture(&r(b"STR ", vec![]), &all).is_none());
        assert!(resource_picture(&r(b"ICN#", vec![0; 10]), &all)
            .unwrap()
            .is_err());
    }

    #[test]
    fn a_cicn_decodes_with_its_table_and_mask() {
        // 8x2, 2 bits a pixel; mask hides the last column.
        let (w, h) = (8usize, 2usize);
        let mut d = vec![0u8; 82];
        d[4..6].copy_from_slice(&(0x8000u16 | 2).to_be_bytes());
        d[10..12].copy_from_slice(&(h as u16).to_be_bytes());
        d[12..14].copy_from_slice(&(w as u16).to_be_bytes());
        d[32..34].copy_from_slice(&2u16.to_be_bytes());
        d[54..56].copy_from_slice(&1u16.to_be_bytes()); // mask rowBytes
        d[68..70].copy_from_slice(&1u16.to_be_bytes()); // bitmap rowBytes
        d.extend_from_slice(&[0xFE, 0xFE]); // mask
        d.extend_from_slice(&[0, 0]); // 1-bit image
                                      // Colour table: 4 entries by value.
        d.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 3]);
        for (v, rgb) in [
            (0u16, [0xFFFFu16; 3]),
            (1, [0xFFFF, 0, 0]),
            (2, [0, 0xFFFF, 0]),
            (3, [0, 0, 0]),
        ] {
            d.extend_from_slice(&v.to_be_bytes());
            for c in rgb {
                d.extend_from_slice(&c.to_be_bytes());
            }
        }
        d.extend_from_slice(&[0b0001_1011, 0b0001_1011, 0b1111_1111, 0b1111_1111]);
        let p = cicn(&d).unwrap();
        assert_eq!((p.width, p.height), (8, 2));
        assert_eq!(
            [p.get(0, 0), p.get(1, 0), p.get(2, 0), p.get(3, 0)],
            [WHITE, [255, 0, 0, 255], [0, 255, 0, 255], BLACK]
        );
        assert_eq!(p.get(7, 0), CLEAR);
    }

    #[test]
    fn macpaint_with_and_without_a_header() {
        let mut rows = Vec::new();
        for y in 0..720 {
            let mut row = vec![0u8; 72];
            if y == 10 {
                row[0] = 0x80;
            }
            rows.extend(pack(&row));
        }
        for header in [true, false] {
            let mut doc = if header { vec![0u8; 512] } else { Vec::new() };
            doc.extend_from_slice(&rows);
            let p = macpaint(&doc).unwrap();
            assert_eq!((p.width, p.height), (576, 720));
            assert_eq!(
                (p.get(0, 10), p.get(1, 10), p.get(0, 9)),
                (BLACK, WHITE, WHITE)
            );
        }
        assert!(file_picture("x", b"PNTG", &rows).unwrap().is_ok());
        // The same data kept as a 'PNTG' resource.
        let r = Resource {
            kind: *b"PNTG",
            id: 128,
            name: None,
            attrs: 0,
            data: rows,
        };
        let (p, _) = resource_picture(&r, &[]).unwrap().unwrap();
        assert_eq!(p.get(0, 10), BLACK);
    }

    /// A version 1 PICT with a line (stepped over) and a BitsRect, and a
    /// version 2 one with PackBitsRect (8-bit, a colour table) and
    /// DirectBitsRect (32-bit, packing 4), in a file with its 512-byte
    /// header.
    #[test]
    fn pict_bitmaps_are_drawn() {
        let frame = |b: &mut Vec<u8>, w: u16, h: u16| {
            b.extend_from_slice(&[0, 0]);
            for v in [0u16, 0, h, w] {
                b.extend_from_slice(&v.to_be_bytes());
            }
        };
        // Version 1: 16 x 2 1-bit, the first pixel black.
        let mut v1 = Vec::new();
        frame(&mut v1, 16, 2);
        v1.extend_from_slice(&[0x11, 0x01, 0x20]);
        v1.extend_from_slice(&[0; 8]); // a line
        v1.push(0x90);
        v1.extend_from_slice(&2u16.to_be_bytes());
        for r in [[0u16, 0, 2, 16]; 3] {
            for v in r {
                v1.extend_from_slice(&v.to_be_bytes());
            }
        }
        v1.extend_from_slice(&[0, 0]); // mode
        v1.extend_from_slice(&[0x80, 0, 0, 0]);
        v1.push(0xFF);
        let (p, note) = pict(&v1).unwrap();
        assert_eq!(
            (p.width, p.height, p.get(0, 0), p.get(1, 0)),
            (16, 2, BLACK, WHITE)
        );
        assert!(note.unwrap().contains("1 drawing operation"));

        // Version 2, 8 x 2: PackBitsRect 8-bit then DirectBitsRect 32-bit
        // over the second row.
        let mut v2 = vec![0u8; 512];
        frame(&mut v2, 8, 2);
        v2.extend_from_slice(&[0x00, 0x11, 0x02, 0xFF, 0x0C, 0x00]);
        v2.extend_from_slice(&[0; 24]);
        v2.extend_from_slice(&[0x00, 0x98]);
        v2.extend_from_slice(&(0x8000u16 | 8).to_be_bytes());
        for v in [0u16, 0, 2, 8] {
            v2.extend_from_slice(&v.to_be_bytes());
        }
        v2.extend_from_slice(&[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0x48, 0, 0, 0, 0x48, 0, 0, 0, 0, 0, 8, 0, 1, 0, 8, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        // Colour table: value 1 is blue.
        v2.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        v2.extend_from_slice(&[0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        v2.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0xFF, 0xFF]);
        for r in [[0u16, 0, 2, 8]; 2] {
            for v in r {
                v2.extend_from_slice(&v.to_be_bytes());
            }
        }
        v2.extend_from_slice(&[0, 0]);
        for _ in 0..2 {
            let row = pack(&[1, 0, 0, 0, 0, 0, 0, 0]);
            v2.push(row.len() as u8);
            v2.extend_from_slice(&row);
        }
        if v2.len() % 2 == 1 {
            v2.push(0);
        }
        // DirectBitsRect 32-bit, packing 4, 3 components, row 1 only.
        v2.extend_from_slice(&[0x00, 0x9A, 0, 0, 0, 0xFF]);
        v2.extend_from_slice(&(0x8000u16 | 32).to_be_bytes());
        for v in [1u16, 0, 2, 8] {
            v2.extend_from_slice(&v.to_be_bytes());
        }
        v2.extend_from_slice(&[
            0, 0, 0, 4, 0, 0, 0, 0, 0, 0x48, 0, 0, 0, 0x48, 0, 0, 0, 16, 0, 32, 0, 3, 0, 8, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        for r in [[1u16, 0, 2, 8]; 2] {
            for v in r {
                v2.extend_from_slice(&v.to_be_bytes());
            }
        }
        v2.extend_from_slice(&[0, 0]);
        let mut planes = vec![0u8; 24];
        planes[0] = 0xFF; // red plane, first pixel
        planes[8 + 7] = 0xFF; // green plane, last pixel
        let row = pack(&planes);
        v2.push(row.len() as u8);
        v2.extend_from_slice(&row);
        if v2.len() % 2 == 1 {
            v2.push(0);
        }
        v2.extend_from_slice(&[0x00, 0xFF]);
        let (p, note) = pict(&v2).unwrap();
        assert_eq!(note, None);
        assert_eq!(p.get(0, 0), [0, 0, 255, 255], "PackBitsRect, value 1 blue");
        assert_eq!(p.get(1, 0), WHITE);
        assert_eq!(
            (p.get(0, 1), p.get(7, 1), p.get(3, 1)),
            ([255, 0, 0, 255], [0, 255, 0, 255], BLACK)
        );
        assert!(file_picture("Shot.pict", b"????", &v2).unwrap().is_ok());
        // PNG out.
        assert_eq!(&p.png()[..4], b"\x89PNG");
        assert!(pict(b"nothing").is_err());
    }
}
