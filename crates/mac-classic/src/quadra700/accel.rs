//! Planning for the QuickDraw fast path: what a rectangle fill, a scroll or a
//! screen-to-screen copy would draw, decided from a view of the port and the
//! screen. Pure functions; the machine reads the guest's port into the views,
//! asks for a plan and draws it with the card's blitter, or leaves the call to
//! QuickDraw when the answer is a [`Reject`].

/// The ROM's QuickDraw rectangle traps (24-bit PCs): `_PaintRect` ($A8A2),
/// `_EraseRect` ($A8A3), `_InvertRect` ($A8A4) and `_FillRect` ($A8A5). System
/// 7.0.1 and 7.5.3 leave them unpatched (the toolbox table at $E00 points
/// here), unlike `_ScrollRect`, `_CopyBits` and `_StdRect`.
pub(super) const QD_PAINT_RECT: u32 = 0x82_C48C;
pub(super) const QD_ERASE_RECT: u32 = 0x82_C490;
pub(super) const QD_INVERT_RECT: u32 = 0x82_C494;
pub(super) const QD_FILL_RECT: u32 = 0x82_C470;
/// `_ScrollRect` and `_CopyBits`: the System replaces both (its patches in
/// RAM never reach the ROM's routines at $835B20 and $8356C0), so the fast
/// path looks at these calls where the toolbox trap table points at the
/// moment (read once a frame): the entry of whatever handles the trap.
pub(super) const TRAP_SCROLL_RECT: u16 = 0xA8EF;
pub(super) const TRAP_COPY_BITS: u16 = 0xA8EC;

/// A QuickDraw rectangle call the video card's 2D engine can take over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectOp {
    Paint,
    Erase,
    Invert,
    Fill,
}

/// How often the rectangle fast path was used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccelStats {
    /// Calls drawn by the card (fills, then inversions).
    pub fills: u64,
    pub inverts: u64,
    /// Pixels those calls covered.
    pub pixels: u64,
    /// Calls left to QuickDraw because a condition was not met, in all and
    /// by reason (indexed by [`Reject`]).
    pub fallbacks: u64,
    pub rejects: [u64; 12],
    /// `_ScrollRect` and screen-to-screen `_CopyBits` calls drawn by the card.
    pub scrolls: u64,
    pub copies: u64,
}

/// Why a rectangle call is left to QuickDraw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// No current port, or one that could not be read.
    NoPort = 0,
    /// An old-style (black-and-white) port.
    NotColourPort,
    /// The port does not draw on this card's screen in its format (an
    /// offscreen pixel map, another screen, a stale depth).
    NotThisScreen,
    /// A picture, region or polygon is being recorded, custom `grafProcs`
    /// are installed, or the pen is hidden.
    Recording,
    /// The visible or clip region is missing, too large or malformed.
    Region,
    /// Not a plain 8x8 one-bit pattern (a colour pixel pattern).
    Pattern,
    /// `_PaintRect` with a pen mode other than `patCopy`.
    PenMode,
    /// A pixel value that does not fit the screen's depth.
    Colour,
    /// The cursor is on the rectangle: it is hidden first (the machine runs
    /// the guest's `_HideCursor`, draws, then `_ShowCursor`); a call counted
    /// here could not be handled that way.
    Cursor,
    /// `_InvertRect` above 8 bits, or with the highlight mode set.
    InvertMode,
    /// A scroll or copy whose visible part is not one plain case: several
    /// pieces to scroll, a diagonal scroll, scaling, a transfer mode other
    /// than `srcCopy`, a mask region, colours that would tint the copy.
    Shape,
    /// `_CopyBits` between bit maps that are not both this screen.
    NotScreenToScreen,
}

/// What the fast path needs to know about the current port and the screen,
/// read from guest memory: everything [`rect_plan`] decides on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortView {
    /// `portVersion`: a colour port has its two top bits set.
    pub port_version: u16,
    /// `picSave`, `rgnSave`, `polySave` and `grafProcs` ORed together.
    pub recording_or_procs: u32,
    pub pn_vis: i16,
    pub pn_mode: u16,
    /// The port's pixel map: base address, row bytes (flag bits removed),
    /// pixel size and the top-left of its bounds.
    pub base: u32,
    pub row_bytes: u16,
    pub pixel_size: u16,
    pub bounds_top_left: (i16, i16),
    /// `portRect` as (top, left, bottom, right).
    pub port_rect: [i16; 4],
    /// `visRgn` and `clipRgn` as the words of the region record (size,
    /// bounding box, then the scan-line data of a non-rectangular region);
    /// `None` for a missing handle or a region too large to look at.
    pub vis: Option<Vec<u16>>,
    pub clip: Option<Vec<u16>>,
    /// The pattern the call draws with (`None` when it is not a plain 8x8
    /// one-bit pattern) and the port's `fgColor` and `bkColor`: the pixel
    /// values QuickDraw itself draws with (the Color Manager's answer for the
    /// port's RGB colours on this screen).
    pub pattern: Option<[u8; 8]>,
    pub fg_pixel: u32,
    pub bk_pixel: u32,
    /// QuickDraw's `patAlign` global (v, h): where on the screen a pattern's
    /// top-left corner is anchored, modulo 8 (the window frame code sets it
    /// so that title bar stripes line up with the window).
    pub pat_align: (i16, i16),
    /// The rectangle argument (top, left, bottom, right), local coordinates.
    pub rect: [i16; 4],
    /// The cursor: visible, and its rectangle on the screen.
    pub cursor_visible: bool,
    pub cursor_rect: [i16; 4],
    /// `HiliteMode` bit 7 (set = `_InvertRect` really inverts).
    pub invert_is_plain: bool,
}

/// The screen the card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenView {
    /// Base address of the frame buffer.
    pub base: u32,
    pub width: u32,
    pub height: u32,
    pub row_bytes: usize,
    pub bits: u32,
}

/// What the card is to do for a rectangle call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RectPlan {
    /// Nothing is visible: just return.
    Nothing,
    /// Screen rectangles (they do not overlap), the 8x8 pattern, the pixel
    /// values for its one and zero bits and the pattern's origin on the
    /// screen (x, y).
    Fill(Vec<mac_devices::blit::Rect>, [u8; 8], u32, u32, (i32, i32)),
    Invert(Vec<mac_devices::blit::Rect>),
}

/// The largest region record the fast path reads (bytes).
pub const MAX_REGION_BYTES: usize = 4096;

/// The rectangles a QuickDraw region covers, from the words of its record:
/// the size in bytes, the bounding box (top, left, bottom, right) and, when
/// the size is more than 10, scan-line data. Each line of the data is a `v`
/// coordinate, the `h` coordinates at which "inside" flips relative to the
/// line above, and `$7FFF`; a final `$7FFF` ends the region. `None` for a
/// record that does not parse.
pub fn region_rects(words: &[u16]) -> Option<Vec<mac_devices::blit::Rect>> {
    use mac_devices::blit::Rect;
    let size = usize::from(*words.first()?);
    if size < 10 || size % 2 != 0 || words.len() < size / 2 {
        return None;
    }
    let w = |i: usize| i32::from(words[i] as i16);
    let bbox = Rect::from_edges(w(1), w(2), w(3), w(4));
    if size == 10 {
        return Some(if bbox.is_empty() {
            Vec::new()
        } else {
            vec![bbox]
        });
    }
    let data = &words[5..size / 2];
    let mut out = Vec::new();
    // The sorted `h` coordinates at which the current line flips.
    let mut edges: Vec<i32> = Vec::new();
    let mut i = 0;
    let mut prev_v: Option<i32> = None;
    loop {
        let v = i32::from(*data.get(i)? as i16);
        if v == 0x7FFF {
            break;
        }
        // The band above this line, with the edges as they were.
        if let Some(top) = prev_v {
            if v <= top || !edges.len().is_multiple_of(2) {
                return None;
            }
            for pair in edges.as_chunks::<2>().0 {
                out.push(Rect::from_edges(top, pair[0], v, pair[1]));
            }
        }
        i += 1;
        loop {
            let h = i32::from(*data.get(i)? as i16);
            i += 1;
            if h == 0x7FFF {
                break;
            }
            match edges.binary_search(&h) {
                Ok(at) => {
                    edges.remove(at);
                }
                Err(at) => edges.insert(at, h),
            }
        }
        prev_v = Some(v);
    }
    // A well-formed region ends with every edge cancelled.
    edges.is_empty().then_some(out)
}

/// Decide whether the card can draw a QuickDraw rectangle call exactly as
/// QuickDraw would, and how. An error leaves the call to QuickDraw. The rules:
/// a colour port that draws straight to this card's frame buffer in the
/// screen's own format, nothing being recorded (picture, region, polygon),
/// no custom `grafProcs`, the pen visible, visible and clip regions that
/// parse (the rectangle is clipped to both, whatever their shape), a plain
/// 8x8 one-bit pattern (one bits in the foreground colour, zero bits in the
/// background, as the pixel values the port itself holds) in copy mode, and
/// the cursor not in the way.
pub fn rect_plan(op: RectOp, p: &PortView, screen: &ScreenView) -> Result<RectPlan, Reject> {
    use mac_devices::blit::Rect;
    let pieces = visible_pieces(p, screen, &p.rect)?;
    let edges = |r: &[i16; 4]| {
        Rect::from_edges(
            i32::from(r[0]),
            i32::from(r[1]),
            i32::from(r[2]),
            i32::from(r[3]),
        )
    };
    // What is drawn with is checked before "nothing to draw": a call that
    // QuickDraw would refuse or route elsewhere stays QuickDraw's.
    let plan = match op {
        RectOp::Invert => {
            if !p.invert_is_plain || screen.bits > 8 {
                return Err(Reject::InvertMode);
            }
            RectPlan::Invert(pieces.clone())
        }
        _ => {
            if op == RectOp::Paint && p.pn_mode != 8 {
                return Err(Reject::PenMode);
            }
            let (pat, fg, bk, origin) = pattern_of(p, screen)?;
            RectPlan::Fill(pieces.clone(), pat, fg, bk, origin)
        }
    };
    if pieces.is_empty() {
        return Ok(RectPlan::Nothing);
    }
    // The cursor is drawn into the frame buffer too: while it is on the
    // rectangle it has to be taken off the screen first, as QuickDraw does
    // (ShieldCursor), and put back afterwards.
    let cursor = edges(&p.cursor_rect);
    if p.cursor_visible && pieces.iter().any(|r| cursor.intersects(r)) {
        return Err(Reject::Cursor);
    }
    Ok(plan)
}

/// An 8x8 one-bit pattern, the pixel values for its one and zero bits, and
/// its origin on the screen (x, y).
pub type PatternFill = ([u8; 8], u32, u32, (i32, i32));

/// The port's pattern for a fill with its two pixel values and its origin on
/// the screen.
fn pattern_of(p: &PortView, screen: &ScreenView) -> Result<PatternFill, Reject> {
    let pat = p.pattern.ok_or(Reject::Pattern)?;
    // Pixel values that do not fit the depth are not ones QuickDraw made for
    // this screen.
    if screen.bits < 32 && (p.fg_pixel | p.bk_pixel) >> screen.bits != 0 {
        return Err(Reject::Colour);
    }
    Ok((
        pat,
        p.fg_pixel,
        p.bk_pixel,
        (i32::from(p.pat_align.1), i32::from(p.pat_align.0)),
    ))
}

/// The port checks every fast path shares, then the part of `rect` (local
/// coordinates) that is inside the port rectangle, the visible region and
/// the clip region, as rectangles on the screen.
fn visible_pieces(
    p: &PortView,
    screen: &ScreenView,
    rect: &[i16; 4],
) -> Result<Vec<mac_devices::blit::Rect>, Reject> {
    use mac_devices::blit::Rect;
    if p.port_version & 0xC000 != 0xC000 {
        return Err(Reject::NotColourPort);
    }
    if p.base != screen.base
        || usize::from(p.row_bytes) != screen.row_bytes
        || u32::from(p.pixel_size) != screen.bits
    {
        return Err(Reject::NotThisScreen);
    }
    if p.recording_or_procs != 0 || p.pn_vis < 0 {
        return Err(Reject::Recording);
    }
    let edges = |r: &[i16; 4]| {
        Rect::from_edges(
            i32::from(r[0]),
            i32::from(r[1]),
            i32::from(r[2]),
            i32::from(r[3]),
        )
    };
    let region = |r: &Option<Vec<u16>>| r.as_deref().and_then(region_rects).ok_or(Reject::Region);
    let (vis, clip) = (region(&p.vis)?, region(&p.clip)?);
    // The rectangle inside the port, then inside both regions, moved from
    // local to screen coordinates and kept on the screen.
    let local = edges(rect).intersect(&edges(&p.port_rect));
    let whole = Rect::new(0, 0, screen.width as i32, screen.height as i32);
    let (dx, dy) = (
        -i32::from(p.bounds_top_left.1),
        -i32::from(p.bounds_top_left.0),
    );
    let mut pieces = Vec::new();
    for v in &vis {
        let lv = local.intersect(v);
        if lv.is_empty() {
            continue;
        }
        for c in &clip {
            let piece = lv.intersect(c).offset(dx, dy).intersect(&whole);
            if !piece.is_empty() {
                pieces.push(piece);
            }
        }
    }
    Ok(pieces)
}

/// What the card is to do for a `_ScrollRect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollPlan {
    /// Where the pixels that stay visible come from (top-left on the screen)
    /// and where they go; empty when the scroll moves everything out.
    pub from: (i32, i32),
    pub to: mac_devices::blit::Rect,
    /// The strip left behind, on the screen, and how it is erased (the
    /// port's background pattern).
    pub vacated: mac_devices::blit::Rect,
    pub pattern: PatternFill,
    /// The strip in the port's local coordinates (top, left, bottom, right):
    /// what `updateRgn` becomes.
    pub update: [i16; 4],
}

/// Decide whether the card can do `_ScrollRect(rect, dh, dv, updateRgn)`
/// exactly: the port checks of [`rect_plan`], a scroll along one axis only,
/// and a scrolled area (the rectangle inside the port, the visible and the
/// clip region) that is one whole rectangle on the screen, so that every
/// pixel moved comes from a visible pixel and the area left behind is one
/// strip. The strip is erased with the background pattern and becomes the
/// update region.
pub fn scroll_plan(
    p: &PortView,
    screen: &ScreenView,
    dh: i16,
    dv: i16,
) -> Result<ScrollPlan, Reject> {
    use mac_devices::blit::Rect;
    let pieces = visible_pieces(p, screen, &p.rect)?;
    if (dh == 0) == (dv == 0) || pieces.len() != 1 {
        return Err(Reject::Shape);
    }
    let pattern = pattern_of(p, screen)?;
    let area = pieces[0];
    let (dh, dv) = (i32::from(dh), i32::from(dv));
    let to = area.intersect(&area.offset(dh, dv));
    // What the moved pixels do not cover: one strip at the trailing edge.
    let vacated = if to.is_empty() {
        area
    } else if dh > 0 {
        Rect::new(area.x, area.y, dh, area.h)
    } else if dh < 0 {
        Rect::new(area.x + area.w + dh, area.y, -dh, area.h)
    } else if dv > 0 {
        Rect::new(area.x, area.y, area.w, dv)
    } else {
        Rect::new(area.x, area.y + area.h + dv, area.w, -dv)
    };
    let cursor = Rect::from_edges(
        i32::from(p.cursor_rect[0]),
        i32::from(p.cursor_rect[1]),
        i32::from(p.cursor_rect[2]),
        i32::from(p.cursor_rect[3]),
    );
    if p.cursor_visible && cursor.intersects(&area) {
        return Err(Reject::Cursor);
    }
    // Screen to local coordinates.
    let (left, top) = (
        i32::from(p.bounds_top_left.1),
        i32::from(p.bounds_top_left.0),
    );
    let update = [
        (vacated.y + top) as i16,
        (vacated.x + left) as i16,
        (vacated.y + vacated.h + top) as i16,
        (vacated.x + vacated.w + left) as i16,
    ];
    Ok(ScrollPlan {
        from: (to.x - dh, to.y - dv),
        to,
        vacated,
        pattern,
        update,
    })
}

/// A bit map or pixel map argument of `_CopyBits`, as far as the fast path
/// looks at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitsView {
    pub base: u32,
    /// Row bytes without the flag bits, and the pixel size (1 for an
    /// old-style bit map).
    pub row_bytes: u16,
    pub pixel_size: u16,
    /// (top, left) of its bounds.
    pub bounds_top_left: (i16, i16),
    /// The colour table handle of a pixel map (0 for a bit map).
    pub table: u32,
}

/// What the card is to do for a `_CopyBits`: destination rectangles on the
/// screen and the distance (x, y) from each source pixel to its destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyPlan {
    pub pieces: Vec<mac_devices::blit::Rect>,
    pub delta: (i32, i32),
}

/// Decide whether the card can do a `_CopyBits` exactly: source and
/// destination are both this card's screen in its format with the same
/// colour table (a copy from or to an offscreen pixel map stays QuickDraw's),
/// the destination is the current port's own pixel map (so the port's
/// visible and clip regions apply, as in [`rect_plan`]), `srcCopy`, no mask
/// region, rectangles of the same size (no scaling), a source that lies
/// wholly on the screen, and a black foreground and white background
/// (anything else tints the copy). The copy behaves as if made through a
/// temporary buffer.
#[allow(clippy::too_many_arguments)] // the six CopyBits arguments and the port
pub fn copy_plan(
    p: &PortView,
    screen: &ScreenView,
    src: &BitsView,
    dst: &BitsView,
    src_rect: [i16; 4],
    dst_rect: [i16; 4],
    mode: u16,
    mask_rgn: u32,
) -> Result<CopyPlan, Reject> {
    use mac_devices::blit::Rect;
    let on_screen = |b: &BitsView| {
        b.base == screen.base
            && usize::from(b.row_bytes) == screen.row_bytes
            && u32::from(b.pixel_size) == screen.bits
    };
    if !on_screen(src) || !on_screen(dst) || src.table != dst.table {
        return Err(Reject::NotScreenToScreen);
    }
    // The destination has to be the port's own pixel map: only then do the
    // port's regions clip the copy, in the destination's coordinates.
    if dst.base != p.base || dst.bounds_top_left != p.bounds_top_left {
        return Err(Reject::NotScreenToScreen);
    }
    let size = |r: &[i16; 4]| {
        (
            i32::from(r[3]) - i32::from(r[1]),
            i32::from(r[2]) - i32::from(r[0]),
        )
    };
    if mode != 0 || mask_rgn != 0 || size(&src_rect) != size(&dst_rect) {
        return Err(Reject::Shape);
    }
    // Black on white copies the pixels unchanged.
    let (black, white) = match screen.bits {
        32 => (0, 0x00FF_FFFF),
        16 => (0, 0x7FFF),
        bits => ((1u32 << bits) - 1, 0),
    };
    if p.fg_pixel != black || p.bk_pixel != white {
        return Err(Reject::Shape);
    }
    let pieces = visible_pieces(p, screen, &dst_rect)?;
    // Destination minus source, both in screen coordinates.
    let delta = (
        (i32::from(dst_rect[1]) - i32::from(dst.bounds_top_left.1))
            - (i32::from(src_rect[1]) - i32::from(src.bounds_top_left.1)),
        (i32::from(dst_rect[0]) - i32::from(dst.bounds_top_left.0))
            - (i32::from(src_rect[0]) - i32::from(src.bounds_top_left.0)),
    );
    // Every source pixel has to be on the screen: what QuickDraw copies
    // from beyond the edge of the bit map is not reproduced here.
    let whole = Rect::new(0, 0, screen.width as i32, screen.height as i32);
    if pieces
        .iter()
        .any(|r| !whole.contains(&r.offset(-delta.0, -delta.1)))
    {
        return Err(Reject::Shape);
    }
    let cursor = Rect::from_edges(
        i32::from(p.cursor_rect[0]),
        i32::from(p.cursor_rect[1]),
        i32::from(p.cursor_rect[2]),
        i32::from(p.cursor_rect[3]),
    );
    if p.cursor_visible
        && pieces
            .iter()
            .any(|r| cursor.intersects(r) || cursor.intersects(&r.offset(-delta.0, -delta.1)))
    {
        return Err(Reject::Cursor);
    }
    Ok(CopyPlan { pieces, delta })
}
