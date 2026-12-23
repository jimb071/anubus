//! GPU presentation with wgpu (Vulkan preferred; Metal on macOS).
//!
//! The emulated picture is never converted on the CPU: the raw framebuffer
//! bytes (1/2/4/8-bit indexed, 16-bit 1-5-5-5, 24-bit 00RRGGBB, or plain
//! XRGB words) go into a storage buffer, only the 64 KB chunks that changed
//! since the last frame, and a fragment shader decodes them through the
//! 256-entry palette while it scales (nearest at whole-number scales, a box
//! or bilinear filter otherwise). The egui interface and the status bar stay
//! software-rasterised; they are painted twice, over black and over white,
//! which gives every pixel's alpha, and drawn on top as a premultiplied
//! overlay texture of which only the touched rectangles are re-uploaded.
//! `--renderer software` (or no usable adapter) keeps the softbuffer path.

use bytemuck::{Pod, Zeroable};
use mac_devices::pci::PictureChange;
use std::sync::Arc;
use winit::window::Window;

/// How the bytes of a [`Source`] are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `bits` per pixel, MSB first, through the palette.
    Indexed,
    /// Big-endian 1-5-5-5.
    Rgb555,
    /// Bytes `00 RR GG BB` per pixel.
    Xrgb24Be,
    /// Little-endian 32-bit words 0x00RRGGBB (bytes BB GG RR 00).
    XrgbLe,
}

impl Mode {
    fn code(self) -> u32 {
        match self {
            Mode::Indexed => 0,
            Mode::Rgb555 => 1,
            Mode::Xrgb24Be => 2,
            Mode::XrgbLe => 3,
        }
    }
}

/// One frame of the emulated display, as the machine holds it.
pub struct Source<'a> {
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub stride: usize,
    pub mode: Mode,
    /// Bits per pixel of an indexed picture (1, 2, 4 or 8).
    pub bits: u32,
    pub data: &'a [u8],
    /// 0x00RRGGBB for each index of an indexed picture.
    pub palette: Vec<u32>,
    /// What changed in `data` since the frame last given to the renderer
    /// (`All` when the machine does not keep track): rows that did not
    /// change are not compared or sent again.
    pub change: PictureChange,
}

impl<'a> Source<'a> {
    /// A colour frame of the NuBus card or the on-board video.
    pub fn from_color(f: &mac_core::colorfb::ColorFrame<'a>) -> Source<'a> {
        use mac_core::colorfb::Depth;
        let (mode, bits) = match f.depth {
            Depth::Bpp16 => (Mode::Rgb555, 16),
            Depth::Bpp24 => (Mode::Xrgb24Be, 32),
            d => (Mode::Indexed, d.storage_bits()),
        };
        let palette = f
            .clut
            .iter()
            .map(|c| u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]))
            .collect();
        Source {
            width: f.width,
            height: f.height,
            stride: f.stride,
            mode,
            bits,
            data: f.vram,
            palette,
            change: PictureChange::All,
        }
    }

    /// The 1-bit screen of a compact Mac (1 = `black`).
    pub fn mono(fb: &mac_core::FrameBuffer<'a>, black: u32, white: u32) -> Source<'a> {
        Source {
            width: fb.width,
            height: fb.height,
            stride: fb.stride as usize,
            mode: Mode::Indexed,
            bits: 1,
            data: fb.data,
            palette: vec![white, black],
            change: PictureChange::All,
        }
    }

    /// A 32-bit 0x00RRGGBB frame.
    pub fn xrgb(fb: &mac_core::FrameBuffer<'a>) -> Source<'a> {
        Source {
            width: fb.width,
            height: fb.height,
            stride: fb.stride as usize,
            mode: Mode::XrgbLe,
            bits: 32,
            data: fb.data,
            palette: Vec::new(),
            change: PictureChange::All,
        }
    }
}

/// A pixel rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn from_box(b: [u32; 4]) -> Rect {
        Rect {
            x: b[0],
            y: b[1],
            w: b[2].saturating_sub(b[0]),
            h: b[3].saturating_sub(b[1]),
        }
    }

    fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }
}

/// Whether the picture is scaled to the window by any factor rather than
/// by a whole number: always when it is larger than its area (`win_w` by
/// `view_h`), and for the stretching scales (Fit, Desktop). How it is then
/// filtered is [`picture_filter`]'s choice.
pub fn picture_fit(stretches: bool, win_w: u32, view_h: u32, fw: u32, fh: u32) -> bool {
    stretches || fw > win_w || fh > view_h
}

/// How the picture's pixels are sampled for the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// A whole-number scale: each Mac pixel a block of window pixels.
    Nearest,
    /// Bilinear when enlarging by a fraction, an average of the pixel's
    /// footprint when shrinking.
    Smooth,
    /// Sharp: each window pixel the area average of the Mac pixels it
    /// covers, so each Mac pixel stays a flat block and only the one window
    /// pixel across its edge is a blend, by the share each side covers
    /// ([`sharp_tap`]).
    Sharp,
}

impl Filter {
    /// The shader's code (`Params::misc[1]`).
    fn code(self) -> u32 {
        match self {
            Filter::Nearest => 0,
            Filter::Smooth => 1,
            Filter::Sharp => 2,
        }
    }
}

/// What the user chose for a picture enlarged or shrunk by a fraction
/// (profile `sharp` and `nearest`; F12 > Display).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Smoothing {
    /// Bilinear (an average of the footprint when shrinking).
    #[default]
    Bilinear,
    /// Sharp's area average when enlarging, else bilinear.
    Sharp,
    /// No filtering at any size: the nearest Mac pixel, so blocks of
    /// uneven width at a fractional scale.
    Nearest,
}

impl Smoothing {
    /// From the profile's two switches; `nearest` wins.
    pub fn from_flags(sharp: bool, nearest: bool) -> Smoothing {
        match (nearest, sharp) {
            (true, _) => Smoothing::Nearest,
            (false, true) => Smoothing::Sharp,
            (false, false) => Smoothing::Bilinear,
        }
    }
}

/// The filter for a picture drawn into `dst` with the user's `smoothing`.
pub fn picture_sampling(fw: u32, fh: u32, dst: Rect, smoothing: Smoothing) -> Filter {
    match smoothing {
        Smoothing::Nearest => Filter::Nearest,
        Smoothing::Sharp => picture_filter(fw, fh, dst, true),
        Smoothing::Bilinear => picture_filter(fw, fh, dst, false),
    }
}

/// The filter for a `fw` by `fh` picture drawn into `dst`: nearest at a
/// whole-number scale, the footprint average when it shrinks, and when it
/// is enlarged by a fraction the area average if `sharp`, else bilinear.
pub fn picture_filter(fw: u32, fh: u32, dst: Rect, sharp: bool) -> Filter {
    let (fw, fh) = (fw.max(1), fh.max(1));
    if dst.w.is_multiple_of(fw) && dst.h.is_multiple_of(fh) {
        Filter::Nearest
    } else if sharp && dst.w >= fw && dst.h >= fh {
        Filter::Sharp
    } else {
        Filter::Smooth
    }
}

/// Sharp scaling along one axis: for window pixel `i` of `dst`, the
/// picture's texel `x0` and the weight of the next one (`x0 + 1`, clamped
/// to the picture) in 0.0-1.0. The pixel covers `[i, i + 1) * src / dst` of
/// the picture, at most one texel wide when enlarging: one that lies in a
/// single texel takes it alone, one across an edge between two texels
/// takes each by the share of it that the texel covers (an area average,
/// the same as of the picture enlarged by a whole number with nearest
/// sampling). The picture shader does the same in WGSL (`area_axis`).
pub fn sharp_tap(src: u32, dst: u32, i: u32) -> (u32, f32) {
    let (src, dst) = (src.max(1), dst.max(1));
    // In units of 1/dst of a texel, so a pixel's ends are whole numbers:
    // it covers [a, b) with a = i * src and b = a + src; texel n covers
    // [n * dst, (n + 1) * dst).
    let (a, b) = (
        u64::from(i) * u64::from(src),
        u64::from(i + 1) * u64::from(src),
    );
    let d = u64::from(dst);
    let x0 = a / d;
    let x1 = (b - 1) / d;
    let w = if x1 > x0 {
        (b - x1 * d) as f32 / src as f32
    } else {
        0.0
    };
    ((x0 as u32).min(src - 1), w)
}

/// The picture `rgb` (`fw` by `fh` words of `0x00RRGGBB`) drawn with
/// Sharp's area average ([`sharp_tap`]) into the `dst` rectangle of `out`, a
/// buffer `stride` words wide: the software presenter's Sharp path, and
/// what the shader is checked against.
pub fn sharp_scale(rgb: &[u32], (fw, fh): (u32, u32), out: &mut [u32], stride: u32, dst: Rect) {
    let taps = |src: u32, n: u32| -> Vec<(usize, usize, f32)> {
        (0..n)
            .map(|i| {
                let (a, w) = sharp_tap(src, n, i);
                (a as usize, (a + 1).min(src - 1) as usize, w)
            })
            .collect()
    };
    let (xs, ys) = (taps(fw, dst.w), taps(fh, dst.h));
    let fw = fw as usize;
    let mix = |a: u32, b: u32, w: f32| -> u32 {
        if w == 0.0 || a == b {
            return a;
        }
        let ch = |s: u32| {
            let (p, q) = ((a >> s & 0xFF) as f32, (b >> s & 0xFF) as f32);
            ((p + (q - p) * w).round() as u32) << s
        };
        ch(16) | ch(8) | ch(0)
    };
    for (y, &(r0, r1, wy)) in ys.iter().enumerate() {
        let (top, bottom) = (&rgb[r0 * fw..], &rgb[r1 * fw..]);
        let row = ((dst.y as usize + y) * stride as usize) + dst.x as usize;
        for (x, &(c0, c1, wx)) in xs.iter().enumerate() {
            let a = mix(top[c0], top[c1], wx);
            out[row + x] = if wy == 0.0 {
                a
            } else {
                mix(a, mix(bottom[c0], bottom[c1], wx), wy)
            };
        }
    }
}

/// Where the picture goes in a window: the largest whole-number scale that
/// fits (at least 1), or any scale when `fit`; centred in the area of height
/// `view_h` that starts `top` pixels down.
pub fn picture_rect(win_w: u32, view_h: u32, top: u32, fw: u32, fh: u32, fit: bool) -> Rect {
    let (fw, fh) = (fw.max(1), fh.max(1));
    let (dw, dh) = if fit {
        let f = (f64::from(win_w) / f64::from(fw)).min(f64::from(view_h) / f64::from(fh));
        (
            (f64::from(fw) * f).floor() as u32,
            (f64::from(fh) * f).floor() as u32,
        )
    } else {
        let s = (win_w / fw).min(view_h / fh).max(1);
        (fw * s, fh * s)
    };
    let (dw, dh) = (dw.min(win_w), dh.min(view_h));
    Rect {
        x: (win_w - dw) / 2,
        y: (view_h - dh) / 2 + top,
        w: dw,
        h: dh,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    /// width, height, stride in bytes, mode
    src: [u32; 4],
    /// x, y, width, height of the picture in the window
    dst: [u32; 4],
    /// bits per pixel, filter (`Filter::code`), window width, window height
    misc: [u32; 4],
    bg: [f32; 4],
}

const SHADER: &str = r#"
struct Params {
    src: vec4<u32>,
    dst: vec4<u32>,
    misc: vec4<u32>,
    bg: vec4<f32>,
};
@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> vram: array<u32>;
@group(0) @binding(2) var<storage, read> clut: array<u32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn byte_at(off: u32) -> u32 {
    return (vram[off >> 2u] >> ((off & 3u) * 8u)) & 0xFFu;
}

fn expand5(v: u32) -> u32 {
    let v5 = v & 31u;
    return (v5 << 3u) | (v5 >> 2u);
}

fn texel(x: u32, y: u32) -> vec3<f32> {
    let row = y * P.src.z;
    var rgb: u32 = 0u;
    switch P.src.w {
        case 0u: {
            let bits = P.misc.x;
            let bitpos = x * bits;
            let b = byte_at(row + bitpos / 8u);
            let shift = 8u - bits - (bitpos % 8u);
            let idx = (b >> shift) & ((1u << bits) - 1u);
            rgb = clut[idx];
        }
        case 1u: {
            let o = row + x * 2u;
            let v = (byte_at(o) << 8u) | byte_at(o + 1u);
            rgb = (expand5(v >> 10u) << 16u) | (expand5(v >> 5u) << 8u) | expand5(v);
        }
        case 2u: {
            let o = row + x * 4u;
            rgb = (byte_at(o + 1u) << 16u) | (byte_at(o + 2u) << 8u) | byte_at(o + 3u);
        }
        default: {
            let o = row + x * 4u;
            rgb = (byte_at(o + 2u) << 16u) | (byte_at(o + 1u) << 8u) | byte_at(o);
        }
    }
    return vec3<f32>(f32((rgb >> 16u) & 255u), f32((rgb >> 8u) & 255u), f32(rgb & 255u)) / 255.0;
}

fn texel_c(x: i32, y: i32) -> vec3<f32> {
    let cx = u32(clamp(x, 0, i32(P.src.x) - 1));
    let cy = u32(clamp(y, 0, i32(P.src.y) - 1));
    return texel(cx, cy);
}

// Sharp scaling along one axis (gpu::sharp_tap): window pixel `i` of
// `dst` covers [i, i + 1) * src / dst of the picture, at most one texel
// when enlarging. `.x`: its first texel; `.y`: the share of the pixel that
// the next texel covers. Counted in 1/dst of a texel, so the ends are
// whole numbers and an edge on a pixel boundary blends nothing.
fn area_axis(i: u32, src: u32, dst: u32) -> vec2<f32> {
    let a = i * src;
    let b = a + src;
    let x0 = a / dst;
    let x1 = (b - 1u) / dst;
    var w = 0.0;
    if (x1 > x0) {
        w = f32(b - x1 * dst) / f32(src);
    }
    return vec2<f32>(f32(x0), w);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(floor(pos.xy));
    let rel = px - vec2<i32>(i32(P.dst.x), i32(P.dst.y));
    if (rel.x < 0 || rel.y < 0 || rel.x >= i32(P.dst.z) || rel.y >= i32(P.dst.w)) {
        return P.bg;
    }
    let ux = u32(rel.x);
    let uy = u32(rel.y);
    if (P.misc.y == 0u) {
        // Whole-number scale: the same nearest sampling as the software path.
        return vec4<f32>(texel(ux * P.src.x / P.dst.z, uy * P.src.y / P.dst.w), 1.0);
    }
    let rx = f32(P.src.x) / f32(P.dst.z);
    let ry = f32(P.src.y) / f32(P.dst.w);
    if (P.misc.y == 2u) {
        // Sharp: each pixel the area average of the texels it covers.
        let ax = area_axis(ux, P.src.x, P.dst.z);
        let ay = area_axis(uy, P.src.y, P.dst.w);
        let x0 = i32(ax.x);
        let y0 = i32(ay.x);
        let tx = ax.y;
        let ty = ay.y;
        let a = mix(texel_c(x0, y0), texel_c(x0 + 1, y0), tx);
        let b = mix(texel_c(x0, y0 + 1), texel_c(x0 + 1, y0 + 1), tx);
        return vec4<f32>(mix(a, b, ty), 1.0);
    }
    if (rx > 1.0 || ry > 1.0) {
        // Shrinking: average a box of taps over the pixel's footprint.
        let nx = i32(min(ceil(rx), 4.0));
        let ny = i32(min(ceil(ry), 4.0));
        var acc = vec3<f32>(0.0);
        for (var j = 0; j < ny; j = j + 1) {
            for (var i = 0; i < nx; i = i + 1) {
                let sx = (f32(rel.x) + (f32(i) + 0.5) / f32(nx)) * rx;
                let sy = (f32(rel.y) + (f32(j) + 0.5) / f32(ny)) * ry;
                acc = acc + texel_c(i32(floor(sx)), i32(floor(sy)));
            }
        }
        return vec4<f32>(acc / f32(nx * ny), 1.0);
    }
    // Enlarging by a fraction: bilinear between the four nearest texels.
    let fx = (f32(rel.x) + 0.5) * rx - 0.5;
    let fy = (f32(rel.y) + 0.5) * ry - 0.5;
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let tx = fx - floor(fx);
    let ty = fy - floor(fy);
    let a = mix(texel_c(x0, y0), texel_c(x0 + 1, y0), tx);
    let b = mix(texel_c(x0, y0 + 1), texel_c(x0 + 1, y0 + 1), tx);
    return vec4<f32>(mix(a, b, ty), 1.0);
}
"#;

const OVERLAY_SHADER: &str = r#"
@group(0) @binding(0) var ov: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(ov, vec2<i32>(floor(pos.xy)), 0);
}
"#;

/// Size of the chunks of video RAM that are compared and uploaded.
const CHUNK: usize = 64 * 1024;
/// Background around the picture (0x101010).
const BG: f32 = 16.0 / 255.0;

struct OverlayTex {
    tex: wgpu::Texture,
    bind: wgpu::BindGroup,
    size: (u32, u32),
}

/// Draws a [`Source`] and the interface overlay into any texture view.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pic_pipeline: wgpu::RenderPipeline,
    ov_pipeline: wgpu::RenderPipeline,
    pic_layout: wgpu::BindGroupLayout,
    ov_layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    vram: wgpu::Buffer,
    vram_cap: usize,
    clut: wgpu::Buffer,
    pic_bind: wgpu::BindGroup,
    shadow: Vec<u8>,
    overlay: Option<OverlayTex>,
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Renderer {
        let storage = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let pic_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1),
                storage(2),
            ],
        });
        let ov_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline = |label: &str,
                        src: &str,
                        layout: &wgpu::BindGroupLayout,
                        blend: Option<wgpu::BlendState>| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[layout],
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let pic_pipeline = pipeline("picture", SHADER, &pic_layout, None);
        let ov_pipeline = pipeline(
            "overlay",
            OVERLAY_SHADER,
            &ov_layout,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let clut = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clut"),
            size: 256 * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vram_cap = CHUNK;
        let vram = Self::vram_buffer(&device, vram_cap);
        let pic_bind = Self::pic_bind(&device, &pic_layout, &params, &vram, &clut);
        Renderer {
            device,
            queue,
            pic_pipeline,
            ov_pipeline,
            pic_layout,
            ov_layout,
            params,
            vram,
            vram_cap,
            clut,
            pic_bind,
            shadow: Vec::new(),
            overlay: None,
        }
    }

    fn vram_buffer(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vram"),
            size: cap as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn pic_bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        params: &wgpu::Buffer,
        vram: &wgpu::Buffer,
        clut: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: vram.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: clut.as_entire_binding(),
                },
            ],
        })
    }

    /// Copy the changed parts of the picture's bytes and the palette to the GPU.
    /// Returns how many bytes were sent.
    fn upload(&mut self, src: &Source<'_>) -> usize {
        let need = (src.stride * src.height as usize).min(src.data.len());
        let padded = need.div_ceil(4) * 4;
        let mut sent = 0;
        // What the machine says changed holds only against the shadow of
        // the frame before, at the same size.
        let mut change = src.change;
        if self.shadow.len() != padded || padded > self.vram_cap {
            change = PictureChange::All;
        }
        if padded > self.vram_cap {
            self.vram_cap = padded.next_power_of_two().max(CHUNK);
            self.vram = Self::vram_buffer(&self.device, self.vram_cap);
            self.pic_bind = Self::pic_bind(
                &self.device,
                &self.pic_layout,
                &self.params,
                &self.vram,
                &self.clut,
            );
            self.shadow.clear();
        }
        // The shadow keeps what the GPU holds; a changed picture size
        // (different stride or length) resends everything.
        if self.shadow.len() != padded {
            self.shadow = vec![0xA5; padded];
        }
        // Whole chunks are compared with the live video RAM in place and
        // uploaded from it; only the last, partial one is padded in a small
        // buffer (no per-frame copy of the picture, no allocation).
        // (Rows that did not change are not looked at: comparing a
        // 5120x1440 picture is 29 MB a frame.)
        let (from, to) = match change {
            PictureChange::All => (0, padded),
            PictureChange::Same => (0, 0),
            PictureChange::Rows(a, b) => (
                (a as usize * src.stride).min(padded) / CHUNK * CHUNK,
                (b as usize * src.stride).min(padded),
            ),
        };
        for start in (from..to).step_by(CHUNK) {
            let end = (start + CHUNK).min(padded);
            if end <= need {
                let live = &src.data[start..end];
                if self.shadow[start..end] != *live {
                    self.queue.write_buffer(&self.vram, start as u64, live);
                    self.shadow[start..end].copy_from_slice(live);
                    sent += live.len();
                }
                continue;
            }
            // The chunk that holds the end of the picture: the bytes up to
            // the last whole long word, then the padded remainder.
            let whole = start.max(need / 4 * 4).min(need);
            if whole > start && self.shadow[start..whole] != src.data[start..whole] {
                self.queue
                    .write_buffer(&self.vram, start as u64, &src.data[start..whole]);
                self.shadow[start..whole].copy_from_slice(&src.data[start..whole]);
                sent += whole - start;
            }
            if end > whole {
                let n = end - whole;
                let mut tail = [0u8; 4];
                tail[..need - whole].copy_from_slice(&src.data[whole..need]);
                if self.shadow[whole..end] != tail[..n] {
                    self.queue
                        .write_buffer(&self.vram, whole as u64, &tail[..n]);
                    self.shadow[whole..end].copy_from_slice(&tail[..n]);
                    sent += n;
                }
            }
        }
        let mut pal = [0u32; 256];
        for (d, s) in pal.iter_mut().zip(&src.palette) {
            *d = *s;
        }
        self.queue
            .write_buffer(&self.clut, 0, bytemuck::cast_slice(&pal));
        sent
    }

    /// (Re)create the overlay texture for a window of `size`.
    pub fn set_overlay_size(&mut self, size: (u32, u32)) {
        if self.overlay.as_ref().is_some_and(|o| o.size == size) || size.0 == 0 || size.1 == 0 {
            return;
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("overlay"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay"),
            layout: &self.ov_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        self.overlay = Some(OverlayTex { tex, bind, size });
    }

    /// Replace the overlay pixels (premultiplied 0xAARRGGBB) of `r`.
    pub fn write_overlay(&mut self, r: Rect, px: &[u32]) {
        let Some(o) = &self.overlay else { return };
        if r.is_empty() || px.len() < (r.w * r.h) as usize {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &o.tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: r.x,
                    y: r.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(px),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(r.w * 4),
                rows_per_image: Some(r.h),
            },
            wgpu::Extent3d {
                width: r.w,
                height: r.h,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Draw the picture in `dst` of a `win`-sized target, then the overlay.
    /// Returns the bytes of video RAM that had to be uploaded.
    pub fn render(
        &mut self,
        view: &wgpu::TextureView,
        win: (u32, u32),
        src: &Source<'_>,
        dst: Rect,
        smoothing: Smoothing,
        with_overlay: bool,
    ) -> usize {
        let sent = self.upload(src);
        let filter = picture_sampling(src.width, src.height, dst, smoothing);
        let params = Params {
            src: [src.width, src.height, src.stride as u32, src.mode.code()],
            dst: [dst.x, dst.y, dst.w, dst.h],
            misc: [src.bits, filter.code(), win.0, win.1],
            bg: [BG, BG, BG, 1.0],
        };
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(BG),
                            g: f64::from(BG),
                            b: f64::from(BG),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pic_pipeline);
            pass.set_bind_group(0, &self.pic_bind, &[]);
            pass.draw(0..3, 0..1);
            if let (true, Some(o)) = (with_overlay, &self.overlay) {
                pass.set_pipeline(&self.ov_pipeline);
                pass.set_bind_group(0, &o.bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit([enc.finish()]);
        sent
    }

    /// Render into an offscreen texture and read it back as 0x00RRGGBB words
    /// (used by the tests; the window path presents instead).
    #[cfg(test)]
    pub fn render_to_vec(
        &mut self,
        win: (u32, u32),
        src: &Source<'_>,
        dst: Rect,
        smoothing: Smoothing,
    ) -> Vec<u32> {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d {
                width: win.0,
                height: win.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.render(&view, win, src, dst, smoothing, false);
        let row = (win.0 * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * win.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(win.1),
                },
            },
            wgpu::Extent3d {
                width: win.0,
                height: win.1,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        let _ = self.device.poll(wgpu::PollType::Wait);
        let data = slice.get_mapped_range();
        let mut out = Vec::new();
        for y in 0..win.1 as usize {
            let line = &data[y * row as usize..][..win.0 as usize * 4];
            out.extend(
                line.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]) & 0x00FF_FFFF),
            );
        }
        out
    }
}

/// The CPU half of the interface overlay: two layers the interface is painted
/// into (over black, over white) and the premultiplied result.
pub struct Layers {
    pub black: Vec<u32>,
    pub white: Vec<u32>,
    out: Vec<u32>,
    size: (u32, u32),
    /// Rectangles drawn on the previous frame (they must be wiped).
    prev: Vec<Rect>,
}

impl Layers {
    pub fn new(size: (u32, u32)) -> Layers {
        let n = size.0 as usize * size.1 as usize;
        Layers {
            black: vec![0; n],
            white: vec![0x00FF_FFFF; n],
            out: vec![0; n],
            size,
            prev: Vec::new(),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Wipe what the previous frame drew, so the layers are clean again.
    pub fn begin(&mut self) {
        let prev = std::mem::take(&mut self.prev);
        for r in &prev {
            for y in r.y..(r.y + r.h).min(self.size.1) {
                let a = (y * self.size.0 + r.x) as usize;
                let b = (y * self.size.0 + (r.x + r.w).min(self.size.0)) as usize;
                self.black[a..b].fill(0);
                self.white[a..b].fill(0x00FF_FFFF);
            }
        }
        // Remember them: the overlay copy of these must be cleared too.
        self.prev = prev;
    }

    /// Combine the layers inside `drawn` (what this frame touched) into the
    /// overlay. Returns the rectangles to upload (the wiped ones and the drawn
    /// ones, each with its premultiplied pixels).
    pub fn compose(&mut self, drawn: &[Rect]) -> Vec<(Rect, Vec<u32>)> {
        let mut todo: Vec<Rect> = std::mem::take(&mut self.prev);
        todo.extend(drawn.iter().copied().filter(|r| !r.is_empty()));
        let mut out = Vec::new();
        for r in &todo {
            let mut px = Vec::with_capacity((r.w * r.h) as usize);
            for y in r.y..(r.y + r.h).min(self.size.1) {
                let base = (y * self.size.0) as usize;
                for x in r.x..(r.x + r.w).min(self.size.0) {
                    let i = base + x as usize;
                    let (b, w) = (self.black[i], self.white[i]);
                    // Both layers started as black/white and blend the same
                    // source: white - black = 255 * (1 - alpha) in each channel.
                    let a = 255 - ((w >> 8) & 255).saturating_sub((b >> 8) & 255);
                    let a = if a >= 250 { 255 } else { a };
                    let v = a << 24 | (b & 0x00FF_FFFF);
                    self.out[i] = v;
                    px.push(v);
                }
            }
            out.push((*r, px));
        }
        self.prev = drawn.iter().copied().filter(|r| !r.is_empty()).collect();
        out
    }

    /// Start over for a window of another size.
    pub fn resize(&mut self, size: (u32, u32)) {
        *self = Layers::new(size);
    }
}

/// A window surface with its renderer: what the desktop presents through.
pub struct Gpu {
    renderer: Renderer,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub layers: Layers,
    pub info: String,
    needs_full_overlay: bool,
    /// The machine's picture the renderer holds (the token for
    /// `Mac::picture_change`); `u64::MAX`: none.
    pub seen: u64,
}

impl Gpu {
    /// Try Vulkan first, then whatever else wgpu has; `Err` when there is no
    /// adapter (the caller then keeps the software path).
    pub fn new(window: Arc<Window>) -> Result<Gpu, String> {
        for backends in [wgpu::Backends::VULKAN, wgpu::Backends::all()] {
            if let Ok(g) = Self::with_backends(window.clone(), backends) {
                return Ok(g);
            }
        }
        Err("no usable GPU adapter".into())
    }

    fn with_backends(window: Arc<Window>, backends: wgpu::Backends) -> Result<Gpu, String> {
        // Set up with the process's GPU setup lock held, as the emulated
        // cards' rasterisers do (`mac_devices::gpu_host`); drawing does not
        // take it.
        let (surface, adapter, device, queue) =
            mac_devices::gpu_host::serialized(|| -> Result<_, String> {
                let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                    backends,
                    ..Default::default()
                });
                let surface = instance
                    .create_surface(window.clone())
                    .map_err(|e| e.to_string())?;
                let adapter =
                    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: Some(&surface),
                        force_fallback_adapter: false,
                    }))
                    .map_err(|e| e.to_string())?;
                let (device, queue) = pollster::block_on(
                    adapter.request_device(&wgpu::DeviceDescriptor {
                        label: Some("mac-desktop"),
                        required_features: wgpu::Features::empty(),
                        required_limits: wgpu::Limits::downlevel_defaults()
                            .using_resolution(adapter.limits())
                            .using_alignment(adapter.limits()),
                        memory_hints: wgpu::MemoryHints::default(),
                        trace: wgpu::Trace::Off,
                    }),
                )
                .map_err(|e| e.to_string())?;
                Ok((surface, adapter, device, queue))
            })?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or("surface has no formats")?;
        // The app paces itself at 60 Hz; never block in present.
        let present_mode = [
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Fifo,
        ]
        .into_iter()
        .find(|m| caps.present_modes.contains(m))
        .unwrap_or(wgpu::PresentMode::Fifo);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let ai = adapter.get_info();
        let info = format!("{} ({:?}, {:?})", ai.name, ai.backend, present_mode);
        let mut renderer = Renderer::new(device, queue, format);
        renderer.set_overlay_size((config.width, config.height));
        Ok(Gpu {
            renderer,
            surface,
            layers: Layers::new((config.width, config.height)),
            config,
            info,
            needs_full_overlay: true,
            seen: u64::MAX,
        })
    }

    /// Follow the window's size.
    pub fn resize(&mut self, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if size == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = size.0;
        self.config.height = size.1;
        self.surface.configure(&self.renderer.device, &self.config);
        self.renderer.set_overlay_size(size);
        self.layers.resize(size);
        self.needs_full_overlay = true;
    }

    /// Draw one frame: the picture in `dst` (filtered as `smoothing` asks when
    /// scaled by a fraction), then the interface that was painted into
    /// `layers` inside `drawn`. `Ok(bytes of VRAM uploaded)`.
    pub fn present(
        &mut self,
        src: &Source<'_>,
        dst: Rect,
        smoothing: Smoothing,
        drawn: &[Rect],
    ) -> Result<usize, String> {
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.renderer.device, &self.config);
                // This frame's picture was not taken: the next is compared
                // whole.
                self.seen = u64::MAX;
                return Ok(0);
            }
            Err(e) => return Err(e.to_string()),
        };
        if self.needs_full_overlay {
            // A fresh overlay texture is undefined: clear it whole once.
            let (w, h) = self.layers.size();
            self.renderer
                .write_overlay(Rect { x: 0, y: 0, w, h }, &vec![0; (w * h) as usize]);
            self.needs_full_overlay = false;
        }
        for (r, px) in self.layers.compose(drawn) {
            self.renderer.write_overlay(r, &px);
        }
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let sent = self.renderer.render(
            &view,
            (self.config.width, self.config.height),
            src,
            dst,
            smoothing,
            true,
        );
        frame.present();
        Ok(sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::colorfb::{default_clut, row_bytes, ColorFrame, Depth};

    /// A headless renderer, or `None` when this machine has no adapter.
    fn headless() -> Option<Renderer> {
        // The process's shared instance, as the cards' rasterisers use.
        let (device, queue) = mac_devices::gpu_host::with_instance(|instance| {
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                }))
                .ok()?;
            let (device, queue) = pollster::block_on(
                adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("test"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits())
                        .using_alignment(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::default(),
                    trace: wgpu::Trace::Off,
                }),
            )
            .ok()?;
            Some((device, queue))
        })?;
        Some(Renderer::new(
            device,
            queue,
            wgpu::TextureFormat::Bgra8Unorm,
        ))
    }

    /// A deterministic pseudo-random VRAM image.
    fn noise(n: usize) -> Vec<u8> {
        let mut s = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn the_picture_rect_centres_and_scales() {
        // 640x480 in a 1400x1100 window with a 24-pixel menu: 2x, centred.
        let r = picture_rect(1400, 1076, 24, 640, 480, false);
        assert_eq!(
            r,
            Rect {
                x: 60,
                y: 24 + 58,
                w: 1280,
                h: 960
            }
        );
        // Fit scales by any factor; 3440x1440 shrinks into 1720x800.
        let r = picture_rect(1720, 800, 0, 3440, 1440, true);
        assert_eq!((r.w, r.h), (1720, 720));
        // Never smaller than 1x even when the window is too small (then it is clamped).
        let r = picture_rect(500, 300, 0, 640, 480, false);
        assert_eq!((r.w, r.h), (500, 300));
    }

    /// Sharp no longer changes where the picture goes: with Fit it fills
    /// the window as Fit does (the 1280x1024 desktop at 0.97x under a
    /// status strip in a tiled 1900x1026 window, a 1024x768 game at 1.31x
    /// instead of a 1x island in the middle), and only the filter differs:
    /// the area average when enlarging by a fraction, nearest at a whole
    /// number, the footprint average when shrinking.
    #[test]
    fn sharp_fills_the_window_and_only_changes_the_filter() {
        let place = |stretches, (ww, vh), (fw, fh)| {
            let fit = picture_fit(stretches, ww, vh, fw, fh);
            (fit, picture_rect(ww, vh, 0, fw, fh, fit))
        };
        let (fit, r) = place(true, (1900, 1004), (1024, 768));
        assert!(fit);
        assert_eq!((r.w, r.h), (1338, 1004));
        assert_eq!(picture_filter(1024, 768, r, true), Filter::Sharp);
        assert_eq!(picture_filter(1024, 768, r, false), Filter::Smooth);
        // Shrinking (the 1280x1024 desktop under the status strip): the
        // average either way.
        let (_, r) = place(true, (1900, 1004), (1280, 1024));
        assert_eq!((r.w, r.h), (1255, 1004));
        assert_eq!(picture_filter(1280, 1024, r, true), Filter::Smooth);
        // A whole number: nearest either way.
        let (_, r) = place(true, (1920, 960), (640, 480));
        assert_eq!((r.w, r.h), (1280, 960));
        assert_eq!(picture_filter(640, 480, r, true), Filter::Nearest);
        // The whole-number scales stay whole.
        assert!(!picture_fit(false, 1900, 1040, 640, 480));
        assert!(picture_fit(false, 1000, 700, 1280, 1024), "too big");
    }

    /// Sharp's taps: at a whole-number scale exactly nearest; at a fraction
    /// every window pixel takes one texel alone except the one pixel that
    /// straddles each edge between two texels, which blends them by exactly
    /// the share of it that lies past the edge.
    #[test]
    fn nearest_is_never_filtered_and_wins_over_sharp() {
        let r = picture_rect(1920, 1080, 0, 640, 480, true);
        assert_eq!((r.w, r.h), (1440, 1080), "2.25x");
        assert_eq!(Smoothing::from_flags(false, false), Smoothing::Bilinear);
        assert_eq!(Smoothing::from_flags(true, false), Smoothing::Sharp);
        assert_eq!(Smoothing::from_flags(false, true), Smoothing::Nearest);
        assert_eq!(Smoothing::from_flags(true, true), Smoothing::Nearest);
        assert_eq!(
            picture_sampling(640, 480, r, Smoothing::Bilinear),
            Filter::Smooth
        );
        assert_eq!(
            picture_sampling(640, 480, r, Smoothing::Sharp),
            Filter::Sharp
        );
        assert_eq!(
            picture_sampling(640, 480, r, Smoothing::Nearest),
            Filter::Nearest
        );
        // Shrunk: averaged unless Nearest.
        let small = picture_rect(800, 600, 0, 1280, 1024, true);
        assert_eq!(
            picture_sampling(1280, 1024, small, Smoothing::Sharp),
            Filter::Smooth
        );
        assert_eq!(
            picture_sampling(1280, 1024, small, Smoothing::Nearest),
            Filter::Nearest
        );
    }

    #[test]
    fn sharp_taps_blend_only_the_pixel_on_each_edge() {
        for i in 0..30 {
            assert_eq!(sharp_tap(10, 30, i), (i / 3, 0.0), "3x at {i}");
        }
        for (src, dst) in [(1024u32, 1338u32), (640, 1004), (512, 945), (800, 1003)] {
            let mut blends = 0;
            let mut last = 0;
            for i in 0..dst {
                let (x0, w) = sharp_tap(src, dst, i);
                assert!((0.0..1.0).contains(&w), "{src}->{dst} at {i}: {w}");
                assert!(x0 >= last, "monotonic");
                last = x0;
                // The share of the pixel past the edge after texel x0.
                let edge = f64::from(x0 + 1) * f64::from(dst) / f64::from(src);
                let past = (f64::from(i + 1) - edge).clamp(0.0, 1.0);
                assert!(
                    (f64::from(w) - past).abs() < 1e-5,
                    "{src}->{dst} at {i}: {w} vs {past}"
                );
                if w > 0.0 {
                    blends += 1;
                    assert!(
                        f64::from(i) < edge,
                        "{src}->{dst} at {i}: not across the edge"
                    );
                }
            }
            assert!(blends < src, "{src}->{dst}: {blends} blended pixels");
            assert_eq!(sharp_tap(src, dst, dst - 1).0, src - 1);
        }
    }

    /// The software Sharp path. Black and white drawn 5 wide: black, black,
    /// a 50% blend (the middle pixel lies half on each), white, white.
    /// Black, white, black drawn 4 wide (3/4 of a texel a pixel): pixel 1
    /// lies 1/3 on black and 2/3 on white, pixel 2 2/3 on white and 1/3 on
    /// black, so both are 2/3 white (170).
    #[test]
    fn sharp_scale_keeps_texels_flat_and_blends_the_edge_pixel() {
        let mut out = vec![0u32; 5];
        let dst = Rect {
            x: 0,
            y: 0,
            w: 5,
            h: 1,
        };
        sharp_scale(&[0, 0x00FF_FFFF], (2, 1), &mut out, 5, dst);
        assert_eq!(out[0..2], [0, 0]);
        assert_eq!(out[3..5], [0x00FF_FFFF, 0x00FF_FFFF]);
        assert_eq!(out[2] & 0xFF, 128);
        let mut out = vec![0u32; 4];
        let dst = Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 1,
        };
        sharp_scale(&[0, 0x00FF_FFFF, 0], (3, 1), &mut out, 4, dst);
        let blue: Vec<u32> = out.iter().map(|p| p & 0xFF).collect();
        assert_eq!(blue, [0, 170, 170, 0]);
    }

    /// The shader's Sharp matches `sharp_scale` (to a level of rounding) on
    /// a noisy picture enlarged by fractions.
    #[test]
    fn sharp_on_the_gpu_matches_the_cpu() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        let (w, h) = (23u32, 17u32);
        let stride = row_bytes(w, Depth::Bpp24);
        let vram = noise(stride * h as usize);
        let clut = default_clut(Depth::Bpp24);
        let f = ColorFrame {
            width: w,
            height: h,
            depth: Depth::Bpp24,
            stride,
            vram: &vram,
            clut: &clut,
        };
        let mut rgb = Vec::new();
        f.to_xrgb(&mut rgb);
        let src = Source::from_color(&f);
        for (dw, dh) in [(31u32, 23u32), (60, 41), (23 * 2 + 5, 17 * 3 + 2)] {
            let dst = Rect {
                x: 1,
                y: 2,
                w: dw,
                h: dh,
            };
            let win = (dw + 3, dh + 4);
            assert_eq!(picture_filter(w, h, dst, true), Filter::Sharp);
            let got = r.render_to_vec(win, &src, dst, Smoothing::Sharp);
            let mut want = vec![0x0010_1010u32; (win.0 * win.1) as usize];
            sharp_scale(&rgb, (w, h), &mut want, win.0, dst);
            for (k, (g, e)) in got.iter().zip(&want).enumerate() {
                for s in [0, 8, 16] {
                    let d = (i32::try_from(g >> s & 0xFF).unwrap())
                        - (i32::try_from(e >> s & 0xFF).unwrap());
                    assert!(d.abs() <= 1, "{dw}x{dh} at {k}: {g:06x} vs {e:06x}");
                }
            }
        }
    }

    #[test]
    fn the_overlay_alpha_is_recovered_from_the_black_and_white_layers() {
        let mut l = Layers::new((8, 4));
        l.begin();
        // A pixel of colour (200, 100, 50) at 50% alpha blended over each backdrop.
        let blend = |dst: u32| {
            let ch = |s: u32, d: u32| (s * 128 + d * 127) / 255;
            let (r, g, b) = ((dst >> 16) & 255, (dst >> 8) & 255, dst & 255);
            ch(200, r) << 16 | ch(100, g) << 8 | ch(50, b)
        };
        l.black[9] = blend(0);
        l.white[9] = blend(0x00FF_FFFF);
        // An opaque pixel and an untouched one.
        l.black[10] = 0x0011_2233;
        l.white[10] = 0x0011_2233;
        let up = l.compose(&[Rect {
            x: 0,
            y: 1,
            w: 8,
            h: 1,
        }]);
        assert_eq!(up.len(), 1);
        let px = &up[0].1;
        let half = px[1];
        assert!(
            (i32::try_from(half >> 24).unwrap() - 128).abs() <= 2,
            "{half:08x}"
        );
        assert_eq!(px[2], 0xFF11_2233);
        assert_eq!(px[3], 0, "untouched pixels stay transparent");
        // Next frame the same area is wiped and uploaded again.
        l.begin();
        assert_eq!(l.black[9], 0);
        let up = l.compose(&[]);
        assert_eq!(up.len(), 1);
        assert!(up[0].1.iter().all(|p| *p == 0));
    }

    #[test]
    fn every_pixel_format_decodes_on_the_gpu_like_on_the_cpu() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        let (w, h) = (37u32, 21u32);
        for depth in Depth::ALL {
            let stride = row_bytes(w, depth);
            let vram = noise(stride * h as usize);
            let mut clut = default_clut(depth);
            for (i, c) in clut.iter_mut().enumerate() {
                *c = [i as u8, (i * 7) as u8, (255 - i) as u8];
            }
            let f = ColorFrame {
                width: w,
                height: h,
                depth,
                stride,
                vram: &vram,
                clut: &clut,
            };
            let mut want = Vec::new();
            f.to_xrgb(&mut want);
            let src = Source::from_color(&f);
            // 1:1 and at 3x (nearest), exactly as the CPU converts them.
            let got = r.render_to_vec((w, h), &src, Rect { x: 0, y: 0, w, h }, Smoothing::Bilinear);
            assert_eq!(got, want, "{depth:?} at 1x");
            let (w3, h3) = (w * 3 + 6, h * 3 + 4);
            let got = r.render_to_vec(
                (w3, h3),
                &src,
                Rect {
                    x: 3,
                    y: 2,
                    w: w * 3,
                    h: h * 3,
                },
                Smoothing::Bilinear,
            );
            for y in 0..h * 3 {
                for x in 0..w * 3 {
                    let g = got[((y + 2) * w3 + x + 3) as usize];
                    let e = want[((y / 3) * w + x / 3) as usize];
                    assert_eq!(g, e, "{depth:?} 3x at {x},{y}");
                }
            }
            // Outside the picture: the background.
            assert_eq!(got[0], 0x0010_1010);
        }
    }

    /// A guest that switches its screen (Monitors, or the mode the Mac OS
    /// restores while it starts) hands the presenter a picture of another
    /// size, row length and pixel format from one frame to the next: each
    /// is shown as the CPU converts it, with nothing of the frame before
    /// (a row length kept from it would shear the picture).
    #[test]
    fn a_picture_that_changes_size_and_depth_between_frames_is_shown_whole() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        for (w, h, depth) in [
            (640u32, 480u32, Depth::Bpp8),
            (1024, 768, Depth::Bpp16),
            (2560, 1440, Depth::Bpp24),
            (1920, 1080, Depth::Bpp8),
            (640, 480, Depth::Bpp24),
            (640, 480, Depth::Bpp1),
        ] {
            let stride = row_bytes(w, depth);
            let vram = noise(stride * h as usize);
            let clut = default_clut(depth);
            let f = ColorFrame {
                width: w,
                height: h,
                depth,
                stride,
                vram: &vram,
                clut: &clut,
            };
            let mut want = Vec::new();
            f.to_xrgb(&mut want);
            let src = Source::from_color(&f);
            assert_eq!((src.width, src.height, src.stride), (w, h, stride));
            let got = r.render_to_vec((w, h), &src, Rect { x: 0, y: 0, w, h }, Smoothing::Bilinear);
            assert!(got == want, "{w}x{h} {depth:?}");
        }
    }

    #[test]
    fn a_large_ultrawide_frame_uploads_only_what_changed() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        let (w, h) = (3440u32, 200u32);
        let stride = row_bytes(w, Depth::Bpp8);
        let mut vram = noise(stride * h as usize);
        let clut = default_clut(Depth::Bpp8);
        let mut frame = |v: &[u8]| -> usize {
            let f = ColorFrame {
                width: w,
                height: h,
                depth: Depth::Bpp8,
                stride,
                vram: v,
                clut: &clut,
            };
            r.upload(&Source::from_color(&f))
        };
        assert_eq!(frame(&vram), stride * h as usize);
        assert_eq!(frame(&vram), 0, "an unchanged picture sends nothing");
        vram[100_000] ^= 0xFF;
        assert_eq!(frame(&vram), CHUNK, "one changed byte sends one chunk");
    }

    #[test]
    fn rows_the_machine_says_are_unchanged_are_not_compared_or_sent() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        // An Anubus Virtual Display's picture as the G4 hands it over:
        // 32 bits a pixel, 5120 wide (a few rows of it).
        let (w, h) = (5120u32, 64u32);
        let stride = w as usize * 4;
        let mut data = noise(stride * h as usize);
        let mut frame = |d: &[u8], change: PictureChange| -> usize {
            let fb = mac_core::FrameBuffer {
                width: w,
                height: h,
                stride: w * 4,
                format: mac_core::PixelFormat::Xrgb8888,
                data: d,
            };
            let mut src = Source::xrgb(&fb);
            src.change = change;
            r.upload(&src)
        };
        // The first frame goes up whole whatever the machine says.
        assert_eq!(frame(&data, PictureChange::Same), stride * h as usize);
        // Nothing changed: nothing is compared, so even bytes that differ
        // are not sent (the machine's word is taken).
        data[stride * 40] ^= 0xFF;
        assert_eq!(frame(&data, PictureChange::Same), 0);
        // Rows 3 and 4 changed: only chunks under them are looked at.
        data[stride * 3 + 8] ^= 0xFF;
        assert_eq!(frame(&data, PictureChange::Rows(3, 5)), CHUNK);
        // Everything may have: row 40's byte is found now.
        assert_eq!(frame(&data, PictureChange::All), CHUNK);
        assert_eq!(frame(&data, PictureChange::All), 0);
    }

    #[test]
    fn a_shrunk_ultrawide_picture_averages_instead_of_dropping_pixels() {
        let Some(mut r) = headless() else {
            mac_core::fixtures::skip("no GPU adapter");
            return;
        };
        // A 2x1 checker of black and white shrunk to one pixel is mid-grey.
        let vram = [0b1000_0000u8];
        let src = Source {
            width: 2,
            height: 1,
            stride: 1,
            mode: Mode::Indexed,
            bits: 1,
            data: &vram,
            palette: vec![0x00FF_FFFF, 0x0000_0000],
            change: PictureChange::All,
        };
        let got = r.render_to_vec(
            (1, 1),
            &src,
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            Smoothing::Bilinear,
        );
        let g = got[0] & 255;
        assert!((120..=136).contains(&g), "{g}");
    }
}
