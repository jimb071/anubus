//! Where the Radeon's 3D pixels are made. The card's front end (the
//! command processor, the TCL unit's transform, the state registers, the
//! cut to the near and far planes, culling) is the same whatever draws;
//! the pixels come from one of:
//!
//! - [`Radeon3dBackend::Cpu`]: `anubus_gfx::raster3d`, in the card's own
//!   video RAM. The reference, and the only one that counts pixels.
//! - [`Radeon3dBackend::Gpu`]: the host GPU through wgpu (feature `gpu`,
//!   `radeon_gpu`). The GPU keeps a copy of all of video RAM and draws
//!   into it with the card's addressing and formats; [`RadeonMirror`]
//!   keeps the two copies in step, page by page, as the VSA-100's
//!   `VsaMirror` does: what the host wrote goes up before the GPU draws,
//!   and what the GPU drew comes down before the host reads or writes it
//!   (the 2D engine, the frame-buffer aperture, the command processor,
//!   the display and its cursor, a saved state).
//!
//! A draw the GPU path does not take ([`gpu_takes`]: an L8 target, a write
//! mask that is not whole channels, a target beyond 2048 pixels) is drawn
//! on the CPU over the copy brought down, and its rows go up again.

use crate::anubus_gfx::raster3d::{
    Arg, Combine, Compare, Factor, Filter, Format, Input, Op, State, WinTriangle, Wrap,
};

/// What draws the Radeon's 3D.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Radeon3dBackend {
    #[default]
    Cpu,
    Gpu,
}

impl Radeon3dBackend {
    /// From a name (`cpu`, `gpu`; as `RADEON_3D` and the profile take it).
    pub fn parse(s: &str) -> Option<Radeon3dBackend> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cpu" => Some(Radeon3dBackend::Cpu),
            "gpu" | "host" | "host-gpu" => Some(Radeon3dBackend::Gpu),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Radeon3dBackend::Cpu => "cpu",
            Radeon3dBackend::Gpu => "gpu",
        }
    }

    /// How a settings page names it.
    pub fn label(self) -> &'static str {
        match self {
            Radeon3dBackend::Cpu => "CPU (reference)",
            Radeon3dBackend::Gpu => "Host GPU",
        }
    }

    pub const ALL: [Radeon3dBackend; 2] = [Radeon3dBackend::Cpu, Radeon3dBackend::Gpu];

    /// The backend `RADEON_3D` names, with the variable's text; `None`
    /// when it is not set. An unknown name gives `(None, text)`.
    pub fn from_env() -> Option<(Option<Radeon3dBackend>, String)> {
        let text = std::env::var("RADEON_3D").ok()?;
        Some((Radeon3dBackend::parse(&text), text))
    }
}

/// The largest target, in pixels a side, the GPU path draws into (the
/// R100's own limit).
pub const EXTENT: u32 = 2048;

/// A host GPU drawing the Radeon's 3D into its copy of video RAM.
/// Commands arrive in the guest's order; it may queue them, but a
/// download sees all of them done.
pub trait Radeon3dGpu: Send {
    /// What it runs on (the adapter and graphics API).
    fn describe(&self) -> String;

    /// Triangles drawn with `state`.
    fn draw(&mut self, state: &State, tris: &[WinTriangle]);

    /// A fill of `rect` (`x0, y0, x1, y1`, ends exclusive) of a surface
    /// of `bytes` a pixel (2 or 4) at `offset`, `pitch` bytes a row, with
    /// the low `bytes` of `value`.
    fn fill(&mut self, offset: usize, pitch: usize, bytes: usize, rect: [u32; 4], value: u32);

    /// A copy into `rect` (ends exclusive) of the surface `dst` (offset,
    /// pitch in bytes) from the same-sized rectangle at `from` of the
    /// surface `src`, `bytes` a pixel; an overlap reads the source as it
    /// was before.
    fn copy(
        &mut self,
        src: (usize, usize),
        dst: (usize, usize),
        bytes: usize,
        from: [u32; 2],
        rect: [u32; 4],
    );

    /// `rect` of the surface at `offset` (`pitch` bytes a row, `bytes` a
    /// pixel) set to `pixels`, row after row.
    fn put(&mut self, offset: usize, pitch: usize, bytes: usize, rect: [u32; 4], pixels: &[u32]);

    /// Bytes of video RAM from `addr` (a multiple of 4), the host's copy,
    /// for the GPU's.
    fn upload(&mut self, addr: usize, bytes: &[u8]);

    /// The GPU's copy of each range (`start, end`, multiples of 4) into
    /// `mem`, after everything sent so far.
    fn download(&mut self, ranges: &[(usize, usize)], mem: &mut [u8]);

    /// Start what is queued.
    fn flush(&mut self);

    /// The picture made from the GPU's copy of video RAM, with `words`
    /// from [`crate::rage128::Rage128::present_words`]: `width * height`
    /// 0x00RRGGBB words into `out`. False when this GPU does not present
    /// (the caller makes it on the host instead).
    fn present(&mut self, _words: &[u32], _out: &mut Vec<u32>) -> bool {
        false
    }

    /// Runs of triangles drawn, rectangles of targets unpacked and packed
    /// back (diagnostics).
    fn counts(&self) -> (u64, u64, u64) {
        (0, 0, 0)
    }
}

/// Video RAM in pages, for [`RadeonMirror`].
pub const PAGE: usize = 4096;

/// A Radeon GPU backend and which pages of video RAM each side has
/// changed since the other last saw them. The host's copy (the card's
/// `vram`) is the one the rest of the card reads and writes; the GPU
/// draws into its own.
pub struct RadeonMirror {
    gpu: Box<dyn Radeon3dGpu>,
    host_dirty: Vec<u64>,
    gpu_dirty: Vec<u64>,
    host_count: usize,
    gpu_count: usize,
    len: usize,
    /// Draws the GPU took, and draws made on the CPU instead.
    pub draws: (u64, u64),
    /// 2D engine packets done on the GPU ([`crate::r128_engine::gpu_plan`]).
    pub engine_ops: u64,
    /// Pictures made on the GPU ([`Self::present`]).
    pub presents: u64,
}

impl RadeonMirror {
    /// A mirror of `mem` on `gpu`: all of it goes up now.
    pub fn new(mut gpu: Box<dyn Radeon3dGpu>, mem: &[u8]) -> RadeonMirror {
        let pages = mem.len().div_ceil(PAGE);
        gpu.upload(0, &mem[..mem.len() & !3]);
        RadeonMirror {
            gpu,
            host_dirty: vec![0; pages.div_ceil(64)],
            gpu_dirty: vec![0; pages.div_ceil(64)],
            host_count: 0,
            gpu_count: 0,
            len: mem.len(),
            engine_ops: 0,
            presents: 0,
            draws: (0, 0),
        }
    }

    /// The same GPU over new memory (a loaded state): all of it goes up.
    pub fn renew(self, mem: &[u8]) -> RadeonMirror {
        let mut m = RadeonMirror::new(self.gpu, mem);
        m.draws = self.draws;
        m.engine_ops = self.engine_ops;
        m.presents = self.presents;
        m
    }

    pub fn describe(&self) -> String {
        self.gpu.describe()
    }

    /// The bytes it mirrors.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// See [`Radeon3dGpu::counts`].
    pub fn counts(&self) -> (u64, u64, u64) {
        self.gpu.counts()
    }

    fn pages(&self, lo: usize, hi: usize) -> std::ops::Range<usize> {
        let hi = hi.min(self.len);
        if lo >= hi {
            return 0..0;
        }
        lo / PAGE..hi.div_ceil(PAGE)
    }

    fn mark(bits: &mut [u64], count: &mut usize, p: usize) {
        let (w, b) = (p / 64, 1u64 << (p % 64));
        if bits[w] & b == 0 {
            bits[w] |= b;
            *count += 1;
        }
    }

    /// The host wrote bytes `lo..hi` (pulled first: see [`Self::pull`]).
    pub fn host_wrote(&mut self, lo: usize, hi: usize) {
        for p in self.pages(lo, hi) {
            Self::mark(&mut self.host_dirty, &mut self.host_count, p);
        }
    }

    /// Whether the GPU drew into any of bytes `lo..hi` since the host saw
    /// them.
    pub fn gpu_has(&self, lo: usize, hi: usize) -> bool {
        self.gpu_count != 0
            && self
                .pages(lo, hi)
                .any(|p| self.gpu_dirty[p / 64] & 1 << (p % 64) != 0)
    }

    /// Pages the GPU has drawn into that the host has not seen.
    pub fn gpu_pages(&self) -> usize {
        self.gpu_count
    }

    /// Bring bytes `lo..hi` of `mem` up to the GPU's copy where it drew.
    /// Before the host reads them, and before it writes part of a page
    /// (the page goes up whole afterwards).
    pub fn pull(&mut self, mem: &mut [u8], lo: usize, hi: usize) {
        if self.gpu_count == 0 {
            return;
        }
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for p in self.pages(lo, hi) {
            let (w, b) = (p / 64, 1u64 << (p % 64));
            if self.gpu_dirty[w] & b == 0 {
                continue;
            }
            self.gpu_dirty[w] &= !b;
            self.gpu_count -= 1;
            let (a, e) = (p * PAGE, ((p + 1) * PAGE).min(self.len));
            match runs.last_mut() {
                Some(r) if r.1 == a => r.1 = e,
                _ => runs.push((a, e)),
            }
        }
        if !runs.is_empty() {
            self.gpu.download(&runs, mem);
        }
    }

    /// All the GPU drew, into `mem`.
    pub fn pull_all(&mut self, mem: &mut [u8]) {
        self.pull(mem, 0, self.len);
    }

    /// Before the GPU draws: the pages the host changed go up.
    fn push(&mut self, mem: &[u8]) {
        if self.host_count == 0 {
            return;
        }
        // What is queued was drawn from the memory as it was.
        self.gpu.flush();
        let pages = self.len.div_ceil(PAGE);
        let mut p = 0;
        while p < pages {
            if self.host_dirty[p / 64] & 1 << (p % 64) == 0 {
                p += 1;
                continue;
            }
            let start = p;
            while p < pages && self.host_dirty[p / 64] & 1 << (p % 64) != 0 {
                self.host_dirty[p / 64] &= !(1 << (p % 64));
                p += 1;
            }
            let (a, b) = (start * PAGE, (p * PAGE).min(self.len) & !3);
            self.gpu.upload(a, &mem[a..b]);
        }
        self.host_count = 0;
    }

    fn gpu_writes(&mut self, lo: usize, hi: usize) {
        for p in self.pages(lo, hi) {
            Self::mark(&mut self.gpu_dirty, &mut self.gpu_count, p);
        }
    }

    /// Triangles drawn on the GPU with `state` (which [`gpu_takes`]).
    pub fn draw(&mut self, mem: &[u8], state: &State, tris: &[WinTriangle]) {
        if tris.is_empty() {
            return;
        }
        self.push(mem);
        self.gpu.draw(state, tris);
        self.draws.0 += 1;
        for t in tris {
            for (lo, hi) in writes(state, t.bounds) {
                self.gpu_writes(lo, hi);
            }
        }
    }

    /// A fill on the GPU (see [`Radeon3dGpu::fill`]).
    pub fn fill(
        &mut self,
        mem: &[u8],
        (offset, pitch, bytes): (usize, usize, usize),
        rect: [u32; 4],
        value: u32,
    ) {
        let [x0, y0, x1, y1] = rect.map(|v| v as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.push(mem);
        self.gpu.fill(offset, pitch, bytes, rect, value);
        self.gpu_writes(
            offset + y0 * pitch + x0 * bytes,
            offset + (y1 - 1) * pitch + x1 * bytes,
        );
    }

    /// A copy on the GPU (see [`Radeon3dGpu::copy`]).
    pub fn copy(
        &mut self,
        mem: &[u8],
        (src, dst, bytes): ((usize, usize), (usize, usize), usize),
        from: [u32; 2],
        rect: [u32; 4],
    ) {
        let [x0, y0, x1, y1] = rect.map(|v| v as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.push(mem);
        self.gpu.copy(src, dst, bytes, from, rect);
        self.gpu_writes(
            dst.0 + y0 * dst.1 + x0 * bytes,
            dst.0 + (y1 - 1) * dst.1 + x1 * bytes,
        );
    }

    /// Pixels written on the GPU (see [`Radeon3dGpu::put`]).
    pub fn put(
        &mut self,
        mem: &[u8],
        (offset, pitch, bytes): (usize, usize, usize),
        rect: [u32; 4],
        pixels: &[u32],
    ) {
        let [x0, y0, x1, y1] = rect.map(|v| v as usize);
        if x0 >= x1 || y0 >= y1 || pixels.len() < (x1 - x0) * (y1 - y0) {
            return;
        }
        self.push(mem);
        self.gpu.put(offset, pitch, bytes, rect, pixels);
        self.gpu_writes(
            offset + y0 * pitch + x0 * bytes,
            offset + (y1 - 1) * pitch + x1 * bytes,
        );
    }

    /// The picture made on the GPU (see [`Radeon3dGpu::present`]), after
    /// what the host wrote goes up: nothing comes down but the picture.
    pub fn present(&mut self, mem: &[u8], words: &[u32], out: &mut Vec<u32>) -> bool {
        self.push(mem);
        let made = self.gpu.present(words, out);
        if made {
            self.presents += 1;
        }
        made
    }

    /// A draw made on the CPU instead: count it.
    pub fn drew_on_cpu(&mut self) {
        self.draws.1 += 1;
    }

    /// Start what is queued.
    pub fn flush(&mut self) {
        self.gpu.flush();
    }
}

/// Whether every rectangle of `ops` lies within `len` bytes of video RAM
/// (the CPU draws a packet that reaches past it, as far as it goes).
fn ops_fit(ops: &[crate::r128_engine::GpuOp], len: usize) -> bool {
    let end = |(offset, pitch): (usize, usize), bytes: usize, x1: u32, y1: u32| {
        offset + (y1 as usize).saturating_sub(1) * pitch + x1 as usize * bytes
    };
    ops.iter().all(|o| match *o {
        crate::r128_engine::GpuOp::Fill {
            offset,
            pitch,
            bytes,
            rect,
            ..
        }
        | crate::r128_engine::GpuOp::Put {
            offset,
            pitch,
            bytes,
            rect,
            ..
        } => end((offset, pitch), bytes, rect[2], rect[3]) <= len,
        crate::r128_engine::GpuOp::Copy {
            src,
            dst,
            bytes,
            from,
            rect,
        } => {
            let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
            end(dst, bytes, rect[2], rect[3]) <= len
                && end(src, bytes, from[0] + w, from[1] + h) <= len
        }
    })
}

/// The byte ranges a triangle within `bounds` (`x0, y0, x1, y1`) may
/// write: the target's rows, and the depth buffer's when it is written.
pub fn writes(s: &State, bounds: [i32; 4]) -> Vec<(usize, usize)> {
    let [x0, y0, x1, y1] = bounds.map(|v| v.max(0) as usize);
    if x0 >= x1 || y0 >= y1 {
        return Vec::new();
    }
    let t = &s.target;
    let bpp = t.format.bytes();
    let mut out = vec![(
        t.offset + y0 * t.pitch + x0 * bpp,
        t.offset + (y1 - 1) * t.pitch + x1 * bpp,
    )];
    if let Some(d) = s.depth.filter(|d| d.write) {
        let b = usize::from(d.bits / 8);
        out.push((
            d.offset + y0 * d.pitch + x0 * b,
            d.offset + (y1 - 1) * d.pitch + x1 * b,
        ));
    }
    out
}

/// Whether the GPU path draws with `s`: a target it packs (not L8, which
/// the CPU stores as a luminance), within [`EXTENT`], a write mask of
/// whole channels, at most three stages.
pub fn gpu_takes(s: &State) -> bool {
    let t = &s.target;
    let mask_ok = match t.format {
        Format::Argb8888 | Format::Xrgb8888 => (0..4).all(|k| {
            let m = s.write_mask >> (8 * k) & 0xFF;
            m == 0 || m == 0xFF
        }),
        Format::Rgb565 | Format::Argb1555 => s.write_mask & 0xFFFF == 0xFFFF,
        _ => false,
    };
    // Compressed textures are read on the CPU only.
    let compressed = s
        .textures
        .iter()
        .flatten()
        .any(|t| t.surface.format.block_bytes().is_some());
    mask_ok
        && !compressed
        && t.width <= EXTENT
        && t.pitch.is_multiple_of(4)
        && t.offset.is_multiple_of(4)
        && s.stages.len() <= 3
        && s.depth
            .is_none_or(|d| d.pitch % 4 == 0 && d.offset % 4 == 0)
}

/// The shaders' code for a pixel format.
pub fn format_code(f: Format) -> u32 {
    match f {
        Format::Argb8888 => 0,
        Format::Xrgb8888 => 1,
        Format::Rgba8888 => 2,
        Format::Rgb565 => 3,
        Format::Argb1555 => 4,
        Format::Argb4444 => 5,
        Format::Uyvy => 6,
        Format::Yuyv => 7,
        Format::A8 => 8,
        Format::L8 => 9,
        // Not sampled on the GPU: `gpu_takes` refuses these draws.
        Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => 10,
    }
}

/// A comparison's code (the order of `raster3d::Compare`).
pub fn compare_code(c: Compare) -> u32 {
    match c {
        Compare::Never => 0,
        Compare::Less => 1,
        Compare::LessEqual => 2,
        Compare::Equal => 3,
        Compare::GreaterEqual => 4,
        Compare::Greater => 5,
        Compare::NotEqual => 6,
        Compare::Always => 7,
    }
}

/// A blend factor's code (the order of `raster3d::Factor`).
pub fn factor_code(f: Factor) -> u32 {
    match f {
        Factor::Zero => 0,
        Factor::One => 1,
        Factor::SrcColor => 2,
        Factor::OneMinusSrcColor => 3,
        Factor::SrcAlpha => 4,
        Factor::OneMinusSrcAlpha => 5,
        Factor::DstAlpha => 6,
        Factor::OneMinusDstAlpha => 7,
        Factor::DstColor => 8,
        Factor::OneMinusDstColor => 9,
        Factor::SrcAlphaSaturate => 10,
    }
}

fn op_code(o: Op) -> u32 {
    match o {
        Op::Select => 0,
        Op::Modulate => 1,
        Op::Add => 2,
        Op::AddSigned => 3,
        Op::Subtract => 4,
        Op::Lerp => 5,
        Op::MultiplyAdd => 6,
        Op::MultiplySubtract => 7,
        Op::MultiplyAddSigned => 8,
    }
}

fn input_code(i: Input) -> u32 {
    let arg = match i.arg {
        Arg::Diffuse => 0,
        Arg::Specular => 1,
        Arg::Texture(n) => 2 + u32::from(n & 1),
        Arg::Previous => 4,
        Arg::Constant => 5,
        Arg::Zero => 6,
        Arg::One => 7,
    };
    arg | u32::from(i.invert) << 4 | u32::from(i.alpha) << 5
}

fn wrap_code(w: Wrap) -> u32 {
    match w {
        Wrap::Repeat => 0,
        Wrap::Mirror => 1,
        Wrap::Clamp => 2,
    }
}

/// Words of a state as the shaders read it.
pub const STATE_WORDS: usize = 72;
/// Where things are in it.
pub const S_TARGET: usize = 0; // offset, pitch, format, width
pub const S_DEPTH: usize = 4; // offset, pitch, bits (0: none), func
pub const S_DEPTH_WRITE: usize = 8;
pub const S_ALPHA_TEST: usize = 9; // func (7 and 1.0: none), reference (f32)
pub const S_STAGES: usize = 11; // how many
pub const S_TEX: usize = 12; // 2 x 8: on, offset, pitch, width, height, format, filter, wraps
pub const S_STAGE: usize = 28; // 3 x 14: colour (op, a, b, c, scale), alpha (same), constant
pub const STAGE_WORDS: usize = 14;

/// `s` as the shaders read it.
pub fn encode_state(s: &State) -> [u32; STATE_WORDS] {
    let mut w = [0u32; STATE_WORDS];
    let t = &s.target;
    w[S_TARGET..S_TARGET + 4].copy_from_slice(&[
        t.offset as u32,
        t.pitch as u32,
        format_code(t.format),
        t.width,
    ]);
    if let Some(d) = s.depth {
        w[S_DEPTH..S_DEPTH + 4].copy_from_slice(&[
            d.offset as u32,
            d.pitch as u32,
            u32::from(d.bits),
            compare_code(d.func),
        ]);
        w[S_DEPTH_WRITE] = u32::from(d.write);
    }
    let (func, reference) = s.alpha_test.unwrap_or((Compare::Always, 0.0));
    w[S_ALPHA_TEST] = compare_code(func);
    w[S_ALPHA_TEST + 1] = reference.to_bits();
    w[S_STAGES] = s.stages.len().min(3) as u32;
    for (n, tex) in s.textures.iter().enumerate() {
        let Some(tex) = tex else { continue };
        let sf = &tex.surface;
        w[S_TEX + 8 * n..S_TEX + 8 * n + 8].copy_from_slice(&[
            1,
            sf.offset as u32,
            sf.pitch as u32,
            sf.width,
            sf.height,
            format_code(sf.format),
            u32::from(tex.filter == Filter::Bilinear),
            wrap_code(tex.wrap_s) | wrap_code(tex.wrap_t) << 4,
        ]);
    }
    for (k, st) in s.stages.iter().take(3).enumerate() {
        let at = S_STAGE + STAGE_WORDS * k;
        let half = |c: &Combine| {
            let scale = if c.scale == 0.0 { 1.0 } else { c.scale };
            [
                op_code(c.op),
                input_code(c.a),
                input_code(c.b),
                input_code(c.c),
                scale.to_bits(),
            ]
        };
        w[at..at + 5].copy_from_slice(&half(&st.color));
        w[at + 5..at + 10].copy_from_slice(&half(&st.alpha));
        for (i, c) in st.constant.iter().enumerate() {
            w[at + 10 + i] = c.to_bits();
        }
    }
    w
}

/// Floats a triangle takes in the shaders' buffer: three corners of 16
/// (x, y, z, q, colour, specular, two pairs of texture coordinates),
/// the state's index (as bits) and three of padding, then the pixels it
/// may cover (`x0, y0, x1, y1`).
pub const TRI_FLOATS: usize = 56;

/// A triangle as the shaders read it, with the index of its state.
pub fn encode_triangle(t: &WinTriangle, state: u32) -> [f32; TRI_FLOATS] {
    let mut r = [0.0; TRI_FLOATS];
    for (k, v) in t.v.iter().enumerate() {
        let at = 16 * k;
        r[at..at + 4].copy_from_slice(&v.pos);
        r[at + 4..at + 8].copy_from_slice(&v.color);
        r[at + 8..at + 12].copy_from_slice(&v.specular);
        r[at + 12..at + 14].copy_from_slice(&v.uv[0]);
        r[at + 14..at + 16].copy_from_slice(&v.uv[1]);
    }
    r[48] = f32::from_bits(state);
    for (k, b) in t.bounds.iter().enumerate() {
        r[52 + k] = *b as f32;
    }
    r
}

/// A GPU backend, or why there is none (no `gpu` feature, no adapter).
pub fn create(vram_bytes: usize) -> Result<Box<dyn Radeon3dGpu>, String> {
    #[cfg(feature = "gpu")]
    {
        crate::radeon_gpu::RadeonGpu::new(vram_bytes).map(|g| Box::new(g) as Box<dyn Radeon3dGpu>)
    }
    #[cfg(not(feature = "gpu"))]
    {
        let _ = vram_bytes;
        Err("built without the `gpu` feature".into())
    }
}

impl crate::rage128::Rage128 {
    /// What draws the 3D now.
    pub fn backend_3d(&self) -> Radeon3dBackend {
        if self.gpu3d.is_some() {
            Radeon3dBackend::Gpu
        } else {
            Radeon3dBackend::Cpu
        }
    }

    /// Draw the 3D with `b`. Video RAM comes back from a GPU being left;
    /// a GPU that cannot be had leaves the CPU drawing, with the reason in
    /// `gpu3d_note`.
    pub fn choose_3d(&mut self, b: Radeon3dBackend) {
        self.gpu3d_note = None;
        match b {
            Radeon3dBackend::Cpu => {
                if let Some(mut m) = self.gpu3d.take() {
                    m.pull_all(&mut self.vram);
                }
            }
            Radeon3dBackend::Gpu => {
                if self.gpu3d.is_some() {
                    return;
                }
                match create(self.vram.len()) {
                    Ok(g) => self.gpu3d = Some(Box::new(RadeonMirror::new(g, &self.vram))),
                    Err(e) => self.gpu3d_note = Some(e),
                }
            }
        }
    }

    /// Draw the 3D with `b` from the next 3D draw on: a GPU is only
    /// taken then (for a card whose 3D most sessions never use, the Rage
    /// 128's), the CPU at once.
    pub fn want_3d(&mut self, b: Radeon3dBackend) {
        self.gpu3d_wanted = b == Radeon3dBackend::Gpu && self.gpu3d.is_none();
        if b == Radeon3dBackend::Cpu {
            self.choose_3d(b);
        } else {
            self.gpu3d_note = None;
        }
    }

    /// Before a 3D draw: the GPU [`Rage128::want_3d`] asked for, taken.
    pub(crate) fn take_wanted_3d(&mut self) {
        if std::mem::take(&mut self.gpu3d_wanted) {
            self.choose_3d(Radeon3dBackend::Gpu);
        }
    }

    /// What draws the 3D, or will from the first draw on.
    pub fn wanted_3d(&self) -> Radeon3dBackend {
        if self.gpu3d_wanted {
            Radeon3dBackend::Gpu
        } else {
            self.backend_3d()
        }
    }

    /// `RADEON_3D`'s backend, if it names one (an unknown name is noted
    /// and the CPU kept). True when the variable is set.
    pub fn choose_3d_from_env(&mut self) -> bool {
        match Radeon3dBackend::from_env() {
            Some((Some(b), _)) => {
                self.choose_3d(b);
                true
            }
            Some((None, text)) => {
                self.gpu3d_note = Some(format!("RADEON_3D={text} is not cpu or gpu"));
                true
            }
            None => false,
        }
    }

    /// This card replacing `old` (a loaded state, a restart): the GPU
    /// `old` drew on, given this card's video RAM whole.
    pub fn adopt_3d(&mut self, old: &mut crate::rage128::Rage128) {
        if let Some(m) = old.gpu3d.take() {
            self.gpu3d = Some(Box::new(m.renew(&self.vram)));
        }
        self.gpu3d_note = old.gpu3d_note.take();
        self.gpu3d_wanted = old.gpu3d_wanted;
    }

    /// All the GPU drew, into video RAM (before a state is saved).
    pub fn sync_3d(&mut self) {
        if let Some(m) = self.gpu3d.as_mut() {
            m.pull_all(&mut self.vram);
        }
    }

    /// Before the picture is read ([`Rage128::render_xrgb`]): what the
    /// GPU drew into the displayed frame and the cursor's image, into
    /// video RAM; and what is queued, started.
    pub fn sync_display(&mut self) {
        let Some(m) = self.gpu3d.as_mut() else {
            return;
        };
        m.flush();
        if m.gpu_pages() == 0 {
            return;
        }
        if let Some((_, h, _, offset, pitch)) = self.mode() {
            let lo = offset as usize;
            let hi = lo + h as usize * pitch as usize;
            if let Some(m) = self.gpu3d.as_mut() {
                m.pull(&mut self.vram, lo, hi);
            }
        }
        // The video overlay's source.
        if let Some(o) = self.overlay().filter(|_| self.is_radeon()) {
            let len = self.vram.len();
            for (lo, hi) in o.ranges() {
                if let Some(m) = self.gpu3d.as_mut() {
                    m.pull(&mut self.vram, lo.min(len), hi.min(len));
                }
            }
        }
        if self.is_radeon() {
            // The cursor's image, 64x64 at 4 bytes at most, counted from
            // the displayed frame (see `draw_cursor`).
            let fb = (self.reg(crate::rage128::radeon::MC_FB_LOCATION) & 0xFFFF) << 16;
            let display = self
                .reg(crate::rage128::radeon::DISPLAY_BASE_ADDR)
                .wrapping_sub(fb) as usize;
            let cur = (self.reg(crate::rage128::reg::CUR_OFFSET) & 0x03FF_FFF0) as usize;
            let base = (cur + display) % self.vram.len().max(1);
            if let Some(m) = self.gpu3d.as_mut() {
                m.pull(&mut self.vram, base, base + 64 * 64 * 4);
            }
        }
    }

    /// The picture as the display shows it ([`Rage128::render_xrgb`]).
    /// While the GPU holds part of the shown frame, it is made there from
    /// the GPU's copy (the frame's depth, the overlay and the cursor, in
    /// `radeon_present.wgsl`) and only the picture comes down; otherwise
    /// (nothing of the frame on the GPU, or no GPU) on the host, after
    /// [`Self::sync_display`].
    pub fn present_xrgb(&mut self, out: &mut Vec<u32>) -> Option<(u32, u32)> {
        let (w, h, _, offset, pitch) = self.mode()?;
        let (lo, hi) = (
            offset as usize,
            offset as usize + h as usize * pitch as usize,
        );
        if self.gpu3d.as_ref().is_some_and(|m| m.gpu_has(lo, hi)) {
            if let Some(words) = self.present_words() {
                if let Some(m) = self.gpu3d.as_mut() {
                    if m.present(&self.vram, &words, out) {
                        return Some((w, h));
                    }
                }
            }
        }
        self.sync_display();
        self.render_xrgb(out)
    }

    /// A 2D engine packet ([`crate::r128_engine::packet`]) over video RAM
    /// as the GPU left it; what it wrote goes up before the next draw.
    pub(crate) fn engine_packet(
        &mut self,
        op: u32,
        d: &[u32],
        defaults: &crate::r128_engine::Defaults,
    ) -> bool {
        if let Some(m) = self.gpu3d.as_mut() {
            // Plain fills and copies are done where video RAM's pixels
            // are, on the GPU: nothing comes down. Only within what the GPU
            // mirrors: a copy from AGP memory reads it from a stretch staged
            // past the end of video RAM (`radeon_agp_source`), which only
            // the host has.
            if let Some((ops, pixels)) = crate::r128_engine::gpu_plan(op, d, defaults)
                .filter(|(ops, _)| ops_fit(ops, m.len()))
            {
                for o in ops {
                    match o {
                        crate::r128_engine::GpuOp::Fill {
                            offset,
                            pitch,
                            bytes,
                            rect,
                            value,
                        } => m.fill(&self.vram, (offset, pitch, bytes), rect, value),
                        crate::r128_engine::GpuOp::Copy {
                            src,
                            dst,
                            bytes,
                            from,
                            rect,
                        } => m.copy(&self.vram, (src, dst, bytes), from, rect),
                        crate::r128_engine::GpuOp::Put {
                            offset,
                            pitch,
                            bytes,
                            rect,
                            pixels,
                        } => m.put(&self.vram, (offset, pitch, bytes), rect, &pixels),
                    }
                }
                m.engine_ops += 1;
                self.engine_pixels += pixels;
                return true;
            }
            // What the packet may read, and the pages it writes part of.
            match crate::r128_engine::touches(op, d, defaults) {
                Some(spans) => {
                    for (lo, hi) in spans {
                        m.pull(&mut self.vram, lo, hi);
                    }
                }
                None => m.pull_all(&mut self.vram),
            }
        }
        let (drawn, written) = crate::r128_engine::packet_written(
            op,
            d,
            defaults,
            &mut self.vram,
            &mut self.engine_pixels,
        );
        if let (Some(m), Some((lo, hi))) = (self.gpu3d.as_mut(), written) {
            m.host_wrote(lo, hi);
        }
        drawn
    }

    /// Before the host reads or writes bytes `lo..hi` of video RAM other
    /// than through the aperture and the 2D engine (the command
    /// processor): what the GPU drew there, brought down.
    pub(crate) fn host_access(&mut self, lo: usize, hi: usize, writes: bool) {
        if let Some(m) = self.gpu3d.as_mut() {
            m.pull(&mut self.vram, lo, hi);
            if writes {
                m.host_wrote(lo, hi);
            }
        }
    }

    /// The triangles of a draw on the GPU, when it draws them: true when
    /// done (the CPU draws them otherwise, see [`Self::cpu_drew_3d`]).
    pub(crate) fn gpu_draw_3d(
        &mut self,
        s: &State,
        tris: &[[crate::anubus_gfx::raster3d::Vertex; 3]],
    ) -> bool {
        let Some(m) = self.gpu3d.as_mut() else {
            return false;
        };
        // A texture past the GPU's copy of video RAM was fetched from AGP
        // memory for this draw (`fetch_agp_textures`).
        let fetched = s
            .textures
            .iter()
            .flatten()
            .any(|t| t.surface.offset >= m.len);
        if !gpu_takes(s) || fetched {
            // On the CPU, over video RAM as the GPU left it.
            m.pull_all(&mut self.vram);
            m.drew_on_cpu();
            return false;
        }
        let mut wins = std::mem::take(&mut self.cp.gpu_wins);
        wins.clear();
        for t in tris {
            crate::anubus_gfx::raster3d::window_triangles(s, t, &mut wins);
        }
        m.draw(&self.vram, s, &wins);
        if let Some(rows) = wins
            .iter()
            .map(|t| (t.bounds[1].max(0) as u32, t.bounds[3].max(0) as u32))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        {
            let base = (s.target.offset / s.target.pitch.max(1)) as u32;
            let rows = (base + rows.0, base + rows.1);
            self.cp.rows_3d = Some(match self.cp.rows_3d {
                Some((a, b)) => (a.min(rows.0), b.max(rows.1)),
                None => rows,
            });
        }
        self.cp.gpu_wins = wins;
        true
    }

    /// A draw the CPU made while a GPU holds video RAM: rows `rows` of
    /// the target (and of the depth buffer) go up before the next draw.
    pub(crate) fn cpu_drew_3d(&mut self, s: &State, rows: (u32, u32)) {
        if let Some(m) = self.gpu3d.as_mut() {
            let bounds = [0, rows.0 as i32, s.target.width as i32, rows.1 as i32];
            for (lo, hi) in writes(s, bounds) {
                m.host_wrote(lo, hi);
            }
        }
    }

    /// A fill of a rectangle of a surface (`offset`, `pitch` bytes a row,
    /// `bytes` a pixel) with `value` on the GPU: true when done.
    pub(crate) fn gpu_fill(
        &mut self,
        surface: (usize, usize, usize),
        rect: [u32; 4],
        value: u32,
    ) -> bool {
        match self.gpu3d.as_mut() {
            Some(m) => {
                m.fill(&self.vram, surface, rect, value);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anubus_gfx::raster3d::{Depth, Stage, Surface, Texture};

    #[test]
    fn backends_are_named_both_ways() {
        for b in Radeon3dBackend::ALL {
            assert_eq!(Radeon3dBackend::parse(b.name()), Some(b));
        }
        assert_eq!(Radeon3dBackend::parse(" GPU "), Some(Radeon3dBackend::Gpu));
        assert_eq!(Radeon3dBackend::parse("vulkan"), None);
    }

    fn target(format: Format) -> Surface {
        Surface {
            offset: 0x1000,
            pitch: 640 * format.bytes(),
            width: 640,
            height: 480,
            format,
        }
    }

    /// A GPU that records what it is asked and holds a copy of memory.
    struct Fake {
        mem: Vec<u8>,
        log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl Radeon3dGpu for Fake {
        fn describe(&self) -> String {
            "fake".into()
        }
        fn draw(&mut self, state: &State, tris: &[WinTriangle]) {
            // Draw a byte of 0xEE at each triangle's first pixel.
            for t in tris {
                let s = &state.target;
                let at = s.offset
                    + t.bounds[1] as usize * s.pitch
                    + t.bounds[0] as usize * s.format.bytes();
                self.mem[at] = 0xEE;
            }
            self.log
                .lock()
                .unwrap()
                .push(format!("draw {}", tris.len()));
        }
        fn fill(&mut self, offset: usize, pitch: usize, bytes: usize, r: [u32; 4], value: u32) {
            for y in r[1] as usize..r[3] as usize {
                for x in r[0] as usize..r[2] as usize {
                    let a = offset + y * pitch + x * bytes;
                    self.mem[a..a + bytes].copy_from_slice(&value.to_le_bytes()[..bytes]);
                }
            }
            self.log.lock().unwrap().push(format!("fill {r:?}"));
        }
        fn copy(
            &mut self,
            src: (usize, usize),
            dst: (usize, usize),
            bytes: usize,
            from: [u32; 2],
            r: [u32; 4],
        ) {
            let old = self.mem.clone();
            for y in 0..(r[3] - r[1]) as usize {
                for x in 0..(r[2] - r[0]) as usize {
                    let s = src.0 + (from[1] as usize + y) * src.1 + (from[0] as usize + x) * bytes;
                    let d = dst.0 + (r[1] as usize + y) * dst.1 + (r[0] as usize + x) * bytes;
                    self.mem[d..d + bytes].copy_from_slice(&old[s..s + bytes]);
                }
            }
            self.log.lock().unwrap().push(format!("copy {r:?}"));
        }
        fn put(&mut self, offset: usize, pitch: usize, bytes: usize, r: [u32; 4], px: &[u32]) {
            let w = (r[2] - r[0]) as usize;
            for y in r[1] as usize..r[3] as usize {
                for x in r[0] as usize..r[2] as usize {
                    let v = px[(y - r[1] as usize) * w + x - r[0] as usize];
                    let a = offset + y * pitch + x * bytes;
                    self.mem[a..a + bytes].copy_from_slice(&v.to_le_bytes()[..bytes]);
                }
            }
            self.log.lock().unwrap().push(format!("put {r:?}"));
        }
        fn upload(&mut self, addr: usize, bytes: &[u8]) {
            self.mem[addr..addr + bytes.len()].copy_from_slice(bytes);
            self.log
                .lock()
                .unwrap()
                .push(format!("up {addr:X}+{:X}", bytes.len()));
        }
        fn download(&mut self, ranges: &[(usize, usize)], mem: &mut [u8]) {
            for &(a, b) in ranges {
                mem[a..b].copy_from_slice(&self.mem[a..b]);
                self.log.lock().unwrap().push(format!("down {a:X}..{b:X}"));
            }
        }
        fn flush(&mut self) {}
    }

    fn tri_at(x: i32, y: i32) -> WinTriangle {
        WinTriangle {
            bounds: [x, y, x + 2, y + 2],
            ..Default::default()
        }
    }

    /// The host's writes go up before a draw, only the pages written; the
    /// pages a draw wrote come down before the host reads them, once;
    /// pages it did not draw into stay as the host has them.
    #[test]
    fn the_mirror_moves_only_the_pages_each_side_changed() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut mem = vec![0u8; 64 * PAGE];
        let fake = Fake {
            mem: vec![0; 64 * PAGE],
            log: log.clone(),
        };
        let mut m = RadeonMirror::new(Box::new(fake), &mem);
        log.lock().unwrap().clear();
        let s = State::new(target(Format::Argb8888));
        // A texture upload by the host, then a draw.
        mem[5 * PAGE + 8] = 0x42;
        m.host_wrote(5 * PAGE + 8, 5 * PAGE + 12);
        m.draw(&mem, &s, &[tri_at(10, 3)]);
        assert_eq!(
            *log.lock().unwrap(),
            ["up 5000+1000".to_string(), "draw 1".into()]
        );
        // The draw's rows (3 and 4 at 2560 bytes a row from 0x1000).
        let px = 0x1000 + 3 * 2560 + 40;
        assert!(m.gpu_has(px, px + 1));
        assert_eq!(mem[px], 0, "not yet seen by the host");
        log.lock().unwrap().clear();
        m.pull(&mut mem, px, px + 4);
        assert_eq!(mem[px], 0xEE);
        assert_eq!(*log.lock().unwrap(), ["down 2000..3000".to_string()]);
        // The rest of the draw's rows (into page 3), then nothing: each
        // page comes down once.
        log.lock().unwrap().clear();
        m.pull_all(&mut mem);
        assert_eq!(*log.lock().unwrap(), ["down 3000..4000".to_string()]);
        log.lock().unwrap().clear();
        m.pull_all(&mut mem);
        assert!(log.lock().unwrap().is_empty());
        // Nothing the host wrote is pending: a draw uploads nothing.
        log.lock().unwrap().clear();
        m.draw(&mem, &s, &[tri_at(0, 100)]);
        assert_eq!(*log.lock().unwrap(), ["draw 1".to_string()]);
    }

    /// A loaded state's memory goes up whole to the GPU kept.
    #[test]
    fn a_renewed_mirror_uploads_the_new_memory_whole() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mem = vec![0u8; 8 * PAGE];
        let fake = Fake {
            mem: vec![0; 8 * PAGE],
            log: log.clone(),
        };
        let m = RadeonMirror::new(Box::new(fake), &mem);
        log.lock().unwrap().clear();
        let loaded = vec![7u8; 8 * PAGE];
        let m = m.renew(&loaded);
        assert_eq!(*log.lock().unwrap(), ["up 0+8000".to_string()]);
        assert_eq!(m.gpu_pages(), 0);
    }

    #[test]
    fn the_gpu_takes_whole_channel_masks_and_known_targets() {
        let mut s = State::new(target(Format::Argb8888));
        assert!(gpu_takes(&s));
        s.write_mask = 0x00FF_FFFF;
        assert!(gpu_takes(&s), "colour without alpha");
        s.write_mask = 0x00F0_FFFF;
        assert!(!gpu_takes(&s), "half a channel");
        let mut s = State::new(target(Format::L8));
        assert!(!gpu_takes(&s), "a luminance target is the CPU's");
        s.target.format = Format::Rgb565;
        s.target.pitch = 1280;
        assert!(gpu_takes(&s));
        s.target.width = 4096;
        assert!(!gpu_takes(&s), "beyond the GPU's targets");
    }

    #[test]
    fn a_state_is_encoded_where_the_shaders_read_it() {
        let mut s = State::new(target(Format::Rgb565));
        s.depth = Some(Depth {
            offset: 0x20_0000,
            pitch: 1280,
            bits: 16,
            func: Compare::LessEqual,
            write: true,
        });
        s.alpha_test = Some((Compare::Greater, 0.5));
        s.textures[1] = Some(Texture {
            surface: Surface {
                offset: 0x40_0000,
                pitch: 256,
                width: 64,
                height: 32,
                format: Format::Rgba8888,
            },
            filter: Filter::Bilinear,
            wrap_s: Wrap::Clamp,
            wrap_t: Wrap::Mirror,
        });
        s.stages.push(Stage::modulate_texture(1));
        let w = encode_state(&s);
        assert_eq!(w[S_TARGET..S_TARGET + 4], [0x1000, 1280, 3, 640]);
        assert_eq!(w[S_DEPTH..S_DEPTH + 4], [0x20_0000, 1280, 16, 2]);
        assert_eq!(w[S_DEPTH_WRITE], 1);
        assert_eq!(
            (w[S_ALPHA_TEST], f32::from_bits(w[S_ALPHA_TEST + 1])),
            (5, 0.5)
        );
        assert_eq!(w[S_STAGES], 1);
        assert_eq!(w[S_TEX], 0, "unit 0 off");
        assert_eq!(
            w[S_TEX + 8..S_TEX + 16],
            [1, 0x40_0000, 256, 64, 32, 2, 1, 2 | 1 << 4]
        );
        // Texture 1 modulated by the previous colour, scale 1.
        assert_eq!(w[S_STAGE..S_STAGE + 5], [1, 3, 4, 0, 1.0f32.to_bits()]);
        let t = WinTriangle {
            bounds: [1, 2, 30, 40],
            ..Default::default()
        };
        let r = encode_triangle(&t, 9);
        assert_eq!(r[48].to_bits(), 9);
        assert_eq!(r[52..56], [1.0, 2.0, 30.0, 40.0]);
    }
}
