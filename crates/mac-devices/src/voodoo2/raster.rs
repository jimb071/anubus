//! Where the Voodoo2's pixels are made. The card's front end (registers,
//! the command FIFO, the setup unit, culling, the counters the guest
//! reads) is the same whatever draws; the rasteriser behind it is one of:
//!
//! - [`RasterBackend::Cpu`]: the model's own pixel pipeline in `f64`, in
//!   `Voodoo2` itself. The reference: deterministic, and the only one that
//!   keeps the pixel counters (`fbiPixelsIn` ...) and the `pixels` count.
//! - [`RasterBackend::GpuRender`]: the host GPU's rasteriser through wgpu,
//!   with its depth test and blender (feature `gpu`).
//! - [`RasterBackend::GpuCompute`]: a compute shader that walks each
//!   batch's triangles in order for every pixel, with the chip's RGB565
//!   buffers, dither, depth functions and blending in the shader (feature
//!   `gpu`).
//!
//! A GPU backend keeps the colour and depth buffers and the texture memory
//! on the GPU; they come back to the host only when something reads them
//! (the display's `frame`, a linear frame buffer read, a test's `pixel`),
//! and a write from the host side (the linear frame buffer) goes through
//! the host copy and back up. See [`Voodoo2Rasterizer`].

/// Which rasteriser draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RasterBackend {
    #[default]
    Cpu,
    GpuRender,
    GpuCompute,
}

impl RasterBackend {
    /// From a name (`cpu`, `render`, `compute`; as `VOODOO2_RASTER` takes
    /// it).
    pub fn parse(s: &str) -> Option<RasterBackend> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cpu" => Some(RasterBackend::Cpu),
            "render" | "gpu-render" | "gpurender" => Some(RasterBackend::GpuRender),
            "compute" | "gpu-compute" | "gpucompute" => Some(RasterBackend::GpuCompute),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            RasterBackend::Cpu => "cpu",
            RasterBackend::GpuRender => "gpu-render",
            RasterBackend::GpuCompute => "gpu-compute",
        }
    }

    /// Every backend, the reference first.
    pub const ALL: [RasterBackend; 3] = [
        RasterBackend::Cpu,
        RasterBackend::GpuCompute,
        RasterBackend::GpuRender,
    ];

    /// How a settings page names it.
    pub fn label(self) -> &'static str {
        match self {
            RasterBackend::Cpu => "CPU (reference)",
            RasterBackend::GpuCompute => "GPU compute",
            RasterBackend::GpuRender => "GPU render",
        }
    }

    /// The backend `VOODOO2_RASTER` names, with the variable's text; `None`
    /// when it is not set. An unknown name gives `(None, text)`.
    pub fn from_env() -> Option<(Option<RasterBackend>, String)> {
        let text = std::env::var("VOODOO2_RASTER").ok()?;
        Some((RasterBackend::parse(&text), text))
    }

    /// Whether this build can draw on a GPU at all (the feature `gpu`).
    pub const GPU_BUILT: bool = cfg!(feature = "gpu");
}

/// One of the card's buffers: a colour buffer (0-2) or the auxiliary
/// (depth) buffer. Each is 1024x1024 16-bit pixels, row after row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Color(usize),
    Aux,
}

impl Target {
    pub const ALL: [Target; 4] = [
        Target::Color(0),
        Target::Color(1),
        Target::Color(2),
        Target::Aux,
    ];

    /// 0-2 the colour buffers, 3 the auxiliary buffer.
    pub fn index(self) -> usize {
        match self {
            Target::Color(b) => b.min(2),
            Target::Aux => 3,
        }
    }
}

/// The register state a triangle is drawn with, as 32-bit words (the
/// layout the shaders read; see the `S_*` offsets).
pub type State = [u32; STATE_WORDS];

/// `fbzColorPath`, `fbzMode`, `alphaMode`, `fogMode`, `fogColor`,
/// `color0`, `color1`, `chromaKey`, `zaColor`.
pub const S_FCP: usize = 0;
pub const S_FBZ: usize = 1;
pub const S_ALPHA: usize = 2;
pub const S_FOG: usize = 3;
pub const S_FOG_COLOR: usize = 4;
pub const S_COLOR0: usize = 5;
pub const S_COLOR1: usize = 6;
pub const S_CHROMA: usize = 7;
pub const S_ZA: usize = 8;
/// The colour buffer drawn into, and the Y origin for the flip
/// (`fbiInit3` bits 31-22).
pub const S_BUFFER: usize = 9;
pub const S_FLIP_H: usize = 10;
/// A VSA-100's: the FBI's `combineMode`, `renderMode`, the colour and
/// auxiliary buffers' addresses and strides (0 on a Voodoo2).
pub const S_COMBINE: usize = 11;
pub const S_RENDER: usize = 12;
pub const S_COL_ADDR: usize = 13;
pub const S_COL_STRIDE: usize = 14;
pub const S_AUX_ADDR: usize = 15;
/// The 32 fog table registers.
pub const S_FOG_TABLE: usize = 16;
/// TMU0's and TMU1's 64 registers from `textureMode`.
pub const S_TMU0: usize = 48;
pub const S_TMU1: usize = 112;
/// A VSA-100's auxiliary buffer stride, then each TMU's own chromaKey,
/// chromaRange and combineMode (TMU0's three, TMU1's three).
pub const S_AUX_STRIDE: usize = 176;
pub const S_TMU_VSA: usize = 177;
/// A VSA-100's `sliCtrl`.
pub const S_SLI: usize = 183;
pub const STATE_WORDS: usize = 184;

/// A triangle as a GPU backend takes it: its vertices and planes (value at
/// vertex A, d/dx, d/dy), in `f32`, and the box of pixels it may cover.
#[derive(Clone, Copy, Debug, Default)]
pub struct TriangleSetup {
    /// A, B, C.
    pub v: [[f32; 2]; 3],
    /// R, G, B, Z, A, W (the FBI's), then TMU0's S, T, W and TMU1's.
    pub planes: [[f32; 3]; 12],
    /// The sign that makes the inside of the edge functions positive.
    pub sign: f32,
    /// Pixels it may cover, before the Y flip: x from `x0` to `x1`, y
    /// from `y0` to `y1` (ends exclusive; clipped).
    pub bounds: [i32; 4],
}

/// Floats a triangle takes in the shaders' triangle buffer.
pub const TRI_FLOATS: usize = 48;

impl TriangleSetup {
    /// The record the shaders read: vertices (6), planes (36), the state's
    /// index (bits of a `u32`), the sign, the bounds.
    pub fn record(&self, state: u32) -> [f32; TRI_FLOATS] {
        let mut r = [0.0; TRI_FLOATS];
        for (k, v) in self.v.iter().enumerate() {
            r[k * 2] = v[0];
            r[k * 2 + 1] = v[1];
        }
        for (k, p) in self.planes.iter().enumerate() {
            r[6 + k * 3..9 + k * 3].copy_from_slice(p);
        }
        r[42] = f32::from_bits(state);
        r[43] = self.sign;
        for (k, b) in self.bounds.iter().enumerate() {
            r[44 + k] = *b as f32;
        }
        r
    }
}

/// A rasteriser behind the card's front end. Commands arrive in the order
/// the guest gave them; a backend may queue them, but a read sees all of
/// them done.
pub trait Voodoo2Rasterizer: Send {
    fn backend(&self) -> RasterBackend;

    /// What it runs on (the adapter and graphics API).
    fn describe(&self) -> String {
        self.backend().name().to_string()
    }

    /// A triangle and the state it is drawn with.
    fn triangle(&mut self, tri: &TriangleSetup, state: &State);

    /// Fill a rectangle (`x0, x1, y0, y1`, ends exclusive) of a buffer
    /// with a 16-bit value.
    fn fill(&mut self, target: Target, rect: [u32; 4], value: u16);

    /// Bytes of a TMU's 4 MB texture memory from `addr`.
    fn texture(&mut self, tmu: usize, addr: usize, bytes: &[u8]);

    /// A TMU's 256 palette entries (`0x00RRGGBB`).
    fn palette(&mut self, tmu: usize, palette: &[u32]);

    /// The buffer as it is after everything sent so far.
    fn read(&mut self, target: Target) -> &[u16];

    /// Replace a buffer (1024x1024) with the host's copy.
    fn replace(&mut self, target: Target, pixels: &[u16]);

    /// A buffer swap: a good time to start what is queued.
    fn swap(&mut self) {}
}

/// A VSA-100's (Voodoo4/5) 3D engine on the host GPU. Its buffers and
/// textures are all in the card's memory, so the GPU keeps a copy of
/// that memory and draws into it with the card's addressing; see
/// [`VsaMirror`] for how the two copies are kept in step.
pub trait VsaRasterizer: Send {
    fn backend(&self) -> RasterBackend;

    /// What it runs on (the adapter and graphics API).
    fn describe(&self) -> String {
        self.backend().name().to_string()
    }

    /// A triangle and the state it is drawn with; `rect` the pixels it
    /// may write (`x0, x1, y0, y1`, ends exclusive): rows of the buffers,
    /// after scan-line interleaving and the Y flip.
    fn triangle(&mut self, tri: &TriangleSetup, state: &State, rect: [u32; 4]);

    /// A `fastfillCMD` of `rect` with the state's colour and depth.
    fn fill(&mut self, state: &State, rect: [u32; 4]);

    /// A TMU's 256 palette entries (`0x00RRGGBB`).
    fn palette(&mut self, tmu: usize, palette: &[u32]);

    /// Bytes of the card's memory from `addr` (a multiple of 4), the
    /// host's copy, for the GPU's.
    fn upload(&mut self, addr: usize, bytes: &[u8]);

    /// The GPU's copy of each range (`start, end`, multiples of 4) into
    /// `mem`, after everything sent so far.
    fn download(&mut self, ranges: &[(usize, usize)], mem: &mut [u8]);

    /// Start what is queued (a swap, or before the host's copy changes).
    fn flush(&mut self);

    /// The render backend: rectangles of the buffers copied into its
    /// targets, and back into the memory, and the runs of triangles
    /// drawn (each was one of both before the targets were kept), so far.
    fn copies(&self) -> (u64, u64, u64) {
        (0, 0, 0)
    }
}

/// The card's memory in pages, for [`VsaMirror`].
pub const PAGE: usize = 4096;

/// A VSA-100's GPU rasteriser and which of the card's memory pages each
/// side has changed since the other last saw them. The host's copy (the
/// card's `mem`) is the one the rest of the card reads and writes; the
/// GPU draws into its own. Before the GPU draws, the pages the host wrote
/// go up; before the host reads or writes a page the GPU drew into, that
/// page comes down. Pages are 4 KB.
pub struct VsaMirror {
    raster: Box<dyn VsaRasterizer>,
    host_dirty: Vec<u64>,
    gpu_dirty: Vec<u64>,
    host_count: usize,
    gpu_count: usize,
    len: usize,
}

impl VsaMirror {
    /// A mirror of `mem` on `raster`: all of it goes up now.
    pub fn new(mut raster: Box<dyn VsaRasterizer>, mem: &[u8]) -> VsaMirror {
        let pages = mem.len().div_ceil(PAGE);
        raster.upload(0, &mem[..mem.len() & !3]);
        VsaMirror {
            raster,
            host_dirty: vec![0; pages.div_ceil(64)],
            gpu_dirty: vec![0; pages.div_ceil(64)],
            host_count: 0,
            gpu_count: 0,
            len: mem.len(),
        }
    }

    pub fn backend(&self) -> RasterBackend {
        self.raster.backend()
    }

    pub fn describe(&self) -> String {
        self.raster.describe()
    }

    /// Pages `lo..hi` of a byte range (clamped to the memory).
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

    /// The host wrote bytes `lo..hi`.
    pub fn host_wrote(&mut self, lo: usize, hi: usize) {
        for p in self.pages(lo, hi) {
            Self::mark(&mut self.host_dirty, &mut self.host_count, p);
        }
    }

    /// Whether the GPU has drawn into page `p` since the host saw it.
    fn gpu_has(&self, p: usize) -> bool {
        self.gpu_dirty[p / 64] & 1 << (p % 64) != 0
    }

    /// Bring bytes `lo..hi` of `mem` up to the GPU's copy, where it drew.
    pub fn pull(&mut self, mem: &mut [u8], lo: usize, hi: usize) {
        if self.gpu_count == 0 {
            return;
        }
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for p in self.pages(lo, hi) {
            if !self.gpu_has(p) {
                continue;
            }
            self.gpu_dirty[p / 64] &= !(1 << (p % 64));
            self.gpu_count -= 1;
            let (a, b) = (p * PAGE, ((p + 1) * PAGE).min(self.len));
            match runs.last_mut() {
                Some(r) if r.1 == a => r.1 = b,
                _ => runs.push((a, b)),
            }
        }
        if !runs.is_empty() {
            self.raster.download(&runs, mem);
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
        self.raster.flush();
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
            self.raster.upload(a, &mem[a..b]);
        }
        self.host_count = 0;
    }

    /// The GPU will write bytes `lo..hi`.
    fn gpu_writes(&mut self, lo: usize, hi: usize) {
        for p in self.pages(lo, hi) {
            Self::mark(&mut self.gpu_dirty, &mut self.gpu_count, p);
        }
    }

    /// A triangle, writing within `writes` (byte ranges of the colour and
    /// auxiliary buffers).
    pub fn triangle(
        &mut self,
        mem: &[u8],
        tri: &TriangleSetup,
        state: &State,
        rect: [u32; 4],
        writes: &[(usize, usize)],
    ) {
        self.push(mem);
        self.raster.triangle(tri, state, rect);
        for &(lo, hi) in writes {
            self.gpu_writes(lo, hi);
        }
    }

    /// A fill, writing within `writes`.
    pub fn fill(&mut self, mem: &[u8], state: &State, rect: [u32; 4], writes: &[(usize, usize)]) {
        self.push(mem);
        self.raster.fill(state, rect);
        for &(lo, hi) in writes {
            self.gpu_writes(lo, hi);
        }
    }

    pub fn palette(&mut self, tmu: usize, palette: &[u32]) {
        self.raster.flush();
        self.raster.palette(tmu, palette);
    }

    /// A swap: a good time to start what is queued.
    pub fn flush(&mut self) {
        self.raster.flush();
    }

    /// See [`VsaRasterizer::copies`].
    pub fn copies(&self) -> (u64, u64, u64) {
        self.raster.copies()
    }
}

/// A VSA-100 GPU rasteriser, or why there is none.
pub fn create_vsa(
    backend: RasterBackend,
    mem_bytes: usize,
) -> Result<Box<dyn VsaRasterizer>, String> {
    match backend {
        RasterBackend::Cpu => Err("the CPU rasteriser is the card's own".into()),
        #[cfg(feature = "gpu")]
        b => {
            super::vsa_gpu::VsaGpu::new(b, mem_bytes).map(|g| Box::new(g) as Box<dyn VsaRasterizer>)
        }
        #[cfg(not(feature = "gpu"))]
        _ => {
            let _ = mem_bytes;
            Err("built without the `gpu` feature".into())
        }
    }
}

/// A GPU rasteriser for TMUs of `tex_bytes` of texture memory each, or why
/// there is none (no `gpu` feature, no adapter).
pub fn create(
    backend: RasterBackend,
    tex_bytes: usize,
) -> Result<Box<dyn Voodoo2Rasterizer>, String> {
    match backend {
        RasterBackend::Cpu => Err("the CPU rasteriser is the card's own".into()),
        #[cfg(feature = "gpu")]
        b => super::gpu::GpuRaster::new(b, tex_bytes)
            .map(|g| Box::new(g) as Box<dyn Voodoo2Rasterizer>),
        #[cfg(not(feature = "gpu"))]
        _ => {
            let _ = tex_bytes;
            Err("built without the `gpu` feature".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backends_are_named_both_ways() {
        for b in [
            RasterBackend::Cpu,
            RasterBackend::GpuRender,
            RasterBackend::GpuCompute,
        ] {
            assert_eq!(RasterBackend::parse(b.name()), Some(b));
        }
        assert_eq!(
            RasterBackend::parse("Render"),
            Some(RasterBackend::GpuRender)
        );
        assert_eq!(RasterBackend::parse("vulkan"), None);
    }

    #[test]
    fn a_triangle_record_puts_the_state_index_in_its_bits() {
        let t = TriangleSetup {
            v: [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]],
            sign: -1.0,
            bounds: [1, 6, 2, 7],
            ..Default::default()
        };
        let r = t.record(12345);
        assert_eq!(r[42].to_bits(), 12345);
        assert_eq!((r[0], r[5], r[43], r[47]), (1.0, 6.0, -1.0, 7.0));
    }
}
