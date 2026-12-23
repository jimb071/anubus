//! The Voodoo2's host-GPU rasterisers through wgpu (feature `gpu`): a
//! render pipeline ([`RasterBackend::GpuRender`]) and a compute shader
//! ([`RasterBackend::GpuCompute`]), sharing the shading code
//! (`common.wgsl`), the texture memory, the palettes, and the queue of
//! triangles and fills. Work is queued in the guest's order and sent at a
//! swap, before a texture or palette change, or when a buffer is read;
//! the buffers stay on the GPU and come back only to be read.

use super::raster::{
    RasterBackend, State, Target, TriangleSetup, Voodoo2Rasterizer, STATE_WORDS, S_ALPHA, S_BUFFER,
    S_FBZ, S_FLIP_H, TRI_FLOATS,
};
use std::collections::HashMap;

const BUF: u32 = 1024;
const PIXELS: usize = (BUF * BUF) as usize;
/// The shaders' line that gives a TMU's texture memory in words (4 MB),
/// rewritten for a rasteriser with more.
const TEX_WORDS_LINE: &str = "const TEX_WORDS: u32 = 1048576u;";

/// `source` for TMUs of `tex_bytes` each.
fn sized(source: String, tex_bytes: u64) -> String {
    debug_assert!(source.contains(TEX_WORDS_LINE));
    source.replace(
        TEX_WORDS_LINE,
        &format!("const TEX_WORDS: u32 = {}u;", tex_bytes / 4),
    )
}
/// Dynamic-offset alignment of the compute backend's parameters.
const PARAM_STRIDE: u64 = 256;

const COMMON: &str = include_str!("common.wgsl");
const COMPUTE: &str = include_str!("compute.wgsl");
const RENDER: &str = include_str!("render.wgsl");

#[derive(Clone, Copy)]
enum Op {
    Tri(u32),
    Fill(u32),
}

#[derive(Clone, Copy)]
struct Fill {
    target: Target,
    rect: [u32; 4],
    value: u16,
}

/// A storage buffer that grows to what it is asked to hold.
pub(super) struct Grow {
    pub(super) buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl Grow {
    pub(super) fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
    ) -> Grow {
        Grow {
            buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 1 << 16,
                usage,
                mapped_at_creation: false,
            }),
            usage,
            label,
        }
    }

    /// Room for `bytes`, then the bytes written at 0.
    pub(super) fn put(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
        let need = (bytes.len() as u64).max(4).next_multiple_of(4);
        if need > self.buf.size() {
            self.buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: need.next_power_of_two(),
                usage: self.usage,
                mapped_at_creation: false,
            });
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buf, 0, bytes);
        }
    }
}

struct Render {
    colors: Vec<wgpu::Texture>,
    color_views: Vec<wgpu::TextureView>,
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    pipelines: HashMap<u32, wgpu::RenderPipeline>,
    /// Fills of colour, and of depth.
    fill_color: wgpu::RenderPipeline,
    fill_depth: wgpu::RenderPipeline,
    fills: Grow,
}

struct Compute {
    color: wgpu::Buffer,
    aux: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    raster: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    params: Grow,
}

enum Imp {
    Render(Box<Render>),
    Compute(Box<Compute>),
}

pub struct GpuRaster {
    device: wgpu::Device,
    queue: wgpu::Queue,
    tex: wgpu::Buffer,
    /// Texture memory a TMU (bytes; the buffer holds both).
    tex_bytes: u64,
    pal: wgpu::Buffer,
    states: Grow,
    tris: Grow,
    staging: wgpu::Buffer,
    /// What is queued: states (deduplicated against the last), triangle
    /// records and where each covers (destination rows), fills, and the
    /// order.
    state_words: Vec<u32>,
    last_state: Option<State>,
    records: Vec<f32>,
    rects: Vec<[u32; 4]>,
    fills: Vec<Fill>,
    ops: Vec<Op>,
    /// Buffers as last read back, while nothing has changed them.
    cache: [Option<Vec<u16>>; 4],
    imp: Imp,
    /// The adapter's name and API.
    adapter: String,
}

pub(super) fn storage(
    binding: u32,
    read_only: bool,
    vis: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// The source and destination factors for a colour blend factor code
/// (`alphaMode` bits 11-8 and 15-12), with the destination alpha always
/// 255 (no alpha planes).
pub(super) fn blend_factor(f: u32, src: bool) -> wgpu::BlendFactor {
    use wgpu::BlendFactor as B;
    match (f, src) {
        (1, _) => B::SrcAlpha,
        (2, true) => B::Dst,
        (2, false) => B::Src,
        (3, _) => B::DstAlpha,
        (4, _) => B::One,
        (5, _) => B::OneMinusSrcAlpha,
        (6, true) => B::OneMinusDst,
        (6, false) => B::OneMinusSrc,
        (7, _) => B::OneMinusDstAlpha,
        (15, true) => B::SrcAlphaSaturated,
        (15, false) => B::Src,
        _ => B::Zero,
    }
}

pub(super) fn compare(f: u32) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    match f {
        0 => C::Never,
        1 => C::Less,
        2 => C::Equal,
        3 => C::LessEqual,
        4 => C::Greater,
        5 => C::NotEqual,
        6 => C::GreaterEqual,
        _ => C::Always,
    }
}

/// What a render pipeline depends on in the state: blending and its
/// factors, the depth function (7 when not testing), depth and colour
/// writes.
fn pipeline_key(s: &State) -> u32 {
    let (alpha, fbz) = (s[S_ALPHA], s[S_FBZ]);
    let blend = alpha & 0x10 != 0;
    let factors = if blend { alpha >> 8 & 0xFFFF } else { 0 };
    let planes = fbz & 1 << 18 != 0;
    let func = if fbz & 0x10 != 0 && !planes {
        fbz >> 5 & 7
    } else {
        7
    };
    let zwrite = fbz & 0x400 != 0 && !planes;
    u32::from(blend) | factors << 1 | func << 17 | u32::from(zwrite) << 20 | (fbz >> 9 & 1) << 21
}

impl GpuRaster {
    /// A rasteriser for TMUs of `tex_bytes` (a power of two) of texture
    /// memory each.
    pub fn new(kind: RasterBackend, tex_bytes: usize) -> Result<GpuRaster, String> {
        let tex_bytes = tex_bytes as u64;
        // The shared instance, with the setup lock held (`gpu_host`).
        let (adapter, device, queue) =
            crate::gpu_host::with_instance(|instance| -> Result<_, String> {
                let adapter =
                    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: None,
                        force_fallback_adapter: false,
                    }))
                    .map_err(|e| format!("no GPU adapter: {e}"))?;
                let limits = wgpu::Limits::default()
                    .using_resolution(adapter.limits())
                    .using_alignment(adapter.limits());
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                        label: Some("voodoo2"),
                        required_features: wgpu::Features::empty(),
                        required_limits: limits,
                        memory_hints: wgpu::MemoryHints::Performance,
                        trace: wgpu::Trace::Off,
                    }))
                    .map_err(|e| format!("no GPU device: {e}"))?;
                Ok((adapter, device, queue))
            })?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let info = adapter.get_info();
        let mut made = Self::build(kind, device, queue, tex_bytes);
        made.adapter = format!("{} ({:?})", info.name, info.backend);
        let error = pollster::block_on(made.device.pop_error_scope());
        match error {
            Some(e) => Err(format!("GPU rasteriser: {e}")),
            None => Ok(made),
        }
    }

    fn build(
        kind: RasterBackend,
        device: wgpu::Device,
        queue: wgpu::Queue,
        tex_bytes: u64,
    ) -> GpuRaster {
        use wgpu::BufferUsages as U;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let tex = buffer(
            "voodoo2 texture memory",
            2 * tex_bytes,
            U::STORAGE | U::COPY_DST,
        );
        let pal = buffer("voodoo2 palettes", 2 * 256 * 4, U::STORAGE | U::COPY_DST);
        let staging = buffer(
            "voodoo2 readback",
            PIXELS as u64 * 4,
            U::MAP_READ | U::COPY_DST,
        );
        let states = Grow::new(&device, "voodoo2 states", U::STORAGE | U::COPY_DST);
        let tris = Grow::new(&device, "voodoo2 triangles", U::STORAGE | U::COPY_DST);
        let imp = match kind {
            RasterBackend::GpuRender => {
                Imp::Render(Box::new(Self::render(&device, &queue, tex_bytes)))
            }
            _ => Imp::Compute(Box::new(Self::compute(&device, tex_bytes))),
        };
        GpuRaster {
            device,
            queue,
            tex,
            tex_bytes,
            pal,
            states,
            tris,
            staging,
            state_words: Vec::new(),
            last_state: None,
            records: Vec::new(),
            rects: Vec::new(),
            fills: Vec::new(),
            ops: Vec::new(),
            cache: Default::default(),
            imp,
            adapter: String::new(),
        }
    }

    fn compute(device: &wgpu::Device, tex_bytes: u64) -> Compute {
        use wgpu::BufferUsages as U;
        let size = |n: u64| n * PIXELS as u64 * 4;
        let color = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voodoo2 colour"),
            size: size(3),
            usage: U::STORAGE | U::COPY_DST | U::COPY_SRC,
            mapped_at_creation: false,
        });
        let aux = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voodoo2 aux"),
            size: size(1),
            usage: U::STORAGE | U::COPY_DST | U::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voodoo2 compute"),
            source: wgpu::ShaderSource::Wgsl(
                sized(format!("{COMPUTE}\n{COMMON}"), tex_bytes).into(),
            ),
        });
        let c = wgpu::ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("voodoo2 compute"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: c,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(32),
                    },
                    count: None,
                },
                storage(1, false, c),
                storage(2, false, c),
                storage(3, true, c),
                storage(4, true, c),
                storage(5, true, c),
                storage(6, true, c),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("voodoo2 compute"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Compute {
            color,
            aux,
            raster: pipeline("raster"),
            fill: pipeline("fill"),
            layout,
            params: Grow::new(device, "voodoo2 params", U::UNIFORM | U::COPY_DST),
        }
    }

    fn render(device: &wgpu::Device, queue: &wgpu::Queue, tex_bytes: u64) -> Render {
        use wgpu::TextureUsages as T;
        let texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: BUF,
                    height: BUF,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: T::RENDER_ATTACHMENT | T::COPY_SRC | T::COPY_DST,
                view_formats: &[],
            })
        };
        let colors: Vec<wgpu::Texture> = (0..3)
            .map(|_| texture("voodoo2 colour", wgpu::TextureFormat::Rgba8Unorm))
            .collect();
        let color_views: Vec<wgpu::TextureView> = colors
            .iter()
            .map(|t| t.create_view(&Default::default()))
            .collect();
        let depth = texture("voodoo2 depth", wgpu::TextureFormat::Depth16Unorm);
        let depth_view = depth.create_view(&Default::default());
        // Black with alpha 255 (the blender's destination alpha; alpha is
        // never written), depth 0.
        let mut enc = device.create_command_encoder(&Default::default());
        for (k, view) in color_views.iter().enumerate() {
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("voodoo2 clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: (k == 0).then_some(
                    wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    },
                ),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        queue.submit([enc.finish()]);
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("voodoo2 render"),
            entries: &[
                storage(0, true, vf),
                storage(1, true, vf),
                storage(2, true, vf),
                storage(3, true, vf),
                storage(4, true, vf),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("voodoo2 render"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voodoo2 render"),
            source: wgpu::ShaderSource::Wgsl(
                sized(format!("{RENDER}\n{COMMON}"), tex_bytes).into(),
            ),
        });
        let fill = |color: bool| {
            Self::pipeline(
                device,
                &pipeline_layout,
                &module,
                ("vs_fill", "fs_fill"),
                None,
                (wgpu::CompareFunction::Always, !color),
                if color {
                    wgpu::ColorWrites::COLOR
                } else {
                    wgpu::ColorWrites::empty()
                },
            )
        };
        Render {
            fill_color: fill(true),
            fill_depth: fill(false),
            colors,
            color_views,
            depth,
            depth_view,
            layout,
            pipeline_layout,
            module,
            pipelines: HashMap::new(),
            fills: Grow::new(
                device,
                "voodoo2 fills",
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ),
        }
    }

    fn pipeline(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        module: &wgpu::ShaderModule,
        entries: (&str, &str),
        blend: Option<wgpu::BlendState>,
        depth: (wgpu::CompareFunction, bool),
        writes: wgpu::ColorWrites,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("voodoo2"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(entries.0),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth16Unorm,
                depth_write_enabled: depth.1,
                depth_compare: depth.0,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(entries.1),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend,
                    write_mask: writes,
                })],
            }),
            multiview: None,
            cache: None,
        })
    }

    /// The render pipeline for a key from [`pipeline_key`].
    fn ensure_pipeline(device: &wgpu::Device, r: &mut Render, key: u32) {
        if r.pipelines.contains_key(&key) {
            return;
        }
        let blend = (key & 1 != 0).then(|| {
            let (sf, df) = (key >> 1 & 0xF, key >> 5 & 0xF);
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: blend_factor(sf, true),
                    dst_factor: blend_factor(df, false),
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }
        });
        let writes = if key >> 21 & 1 != 0 {
            wgpu::ColorWrites::COLOR
        } else {
            wgpu::ColorWrites::empty()
        };
        let p = Self::pipeline(
            device,
            &r.pipeline_layout,
            &r.module,
            ("vs_tri", "fs_tri"),
            blend,
            (compare(key >> 17 & 7), key >> 20 & 1 != 0),
            writes,
        );
        r.pipelines.insert(key, p);
    }

    fn state_index(&mut self, state: &State) -> u32 {
        if self.last_state.as_ref() != Some(state) {
            self.state_words.extend_from_slice(state);
            self.last_state = Some(*state);
        }
        (self.state_words.len() / STATE_WORDS - 1) as u32
    }

    /// Send what is queued.
    fn flush(&mut self) {
        if self.ops.is_empty() {
            return;
        }
        let (device, queue) = (&self.device, &self.queue);
        self.states
            .put(device, queue, bytemuck::cast_slice(&self.state_words));
        self.tris
            .put(device, queue, bytemuck::cast_slice(&self.records));
        let mut enc = device.create_command_encoder(&Default::default());
        match &mut self.imp {
            Imp::Compute(c) => {
                // Runs of triangles, and fills, each a dispatch with its
                // parameters at a dynamic offset.
                let mut params: Vec<u32> = Vec::new();
                let mut dispatches = Vec::new();
                let mut k = 0;
                while k < self.ops.len() {
                    let mut p = [0u32; 64];
                    match self.ops[k] {
                        Op::Tri(first) => {
                            let mut last = first;
                            let mut r = self.rects[first as usize];
                            while let Some(Op::Tri(n)) = self.ops.get(k + 1) {
                                last = *n;
                                let q = self.rects[*n as usize];
                                r = [
                                    r[0].min(q[0]),
                                    r[1].max(q[1]),
                                    r[2].min(q[2]),
                                    r[3].max(q[3]),
                                ];
                                k += 1;
                            }
                            p[..6].copy_from_slice(&[first, last + 1, r[0], r[2], r[1], r[3]]);
                            dispatches.push((true, r));
                        }
                        Op::Fill(f) => {
                            let f = self.fills[f as usize];
                            let r = f.rect;
                            p[2..8].copy_from_slice(&[
                                r[0],
                                r[2],
                                r[1],
                                r[3],
                                f.target.index() as u32,
                                u32::from(f.value),
                            ]);
                            dispatches.push((false, r));
                        }
                    }
                    params.extend_from_slice(&p);
                    k += 1;
                }
                c.params.put(device, queue, bytemuck::cast_slice(&params));
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("voodoo2 compute"),
                    layout: &c.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &c.params.buf,
                                offset: 0,
                                size: wgpu::BufferSize::new(32),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: c.color.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: c.aux.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.tex.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.pal.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: self.states.buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.tris.buf.as_entire_binding(),
                        },
                    ],
                });
                let mut pass = enc.begin_compute_pass(&Default::default());
                for (n, (raster, r)) in dispatches.iter().enumerate() {
                    if r[1] <= r[0] || r[3] <= r[2] {
                        continue;
                    }
                    pass.set_pipeline(if *raster { &c.raster } else { &c.fill });
                    pass.set_bind_group(0, &bind, &[(n as u64 * PARAM_STRIDE) as u32]);
                    pass.dispatch_workgroups(
                        (r[1] - r[0]).div_ceil(8),
                        (r[3] - r[2]).div_ceil(8),
                        1,
                    );
                }
            }
            Imp::Render(r) => {
                // Fills into their buffer.
                let fill_words: Vec<u32> = self
                    .fills
                    .iter()
                    .flat_map(|f| {
                        let [x0, x1, y0, y1] = f.rect;
                        [x0, x1, y0, y1, u32::from(f.value), 0, 0, 0]
                    })
                    .collect();
                r.fills
                    .put(device, queue, bytemuck::cast_slice(&fill_words));
                // Passes: a run of operations on one colour buffer (a
                // depth fill goes with any).
                enum Draw {
                    Tris(u32, u32, u32),
                    Fill(u32, bool),
                }
                let mut passes: Vec<(usize, Vec<Draw>)> = Vec::new();
                let (records, words) = (&self.records, &self.state_words);
                for op in &self.ops {
                    let (buffer, draw) = match *op {
                        Op::Tri(t) => {
                            let s = records[t as usize * TRI_FLOATS + 42].to_bits() as usize;
                            let s = &words[s * STATE_WORDS..(s + 1) * STATE_WORDS];
                            let state: &State = s.try_into().unwrap();
                            let key = pipeline_key(state);
                            Self::ensure_pipeline(device, r, key);
                            (Some(s[S_BUFFER] as usize % 3), Draw::Tris(t, t + 1, key))
                        }
                        Op::Fill(f) => match self.fills[f as usize].target {
                            Target::Color(b) => (Some(b % 3), Draw::Fill(f, true)),
                            Target::Aux => (None, Draw::Fill(f, false)),
                        },
                    };
                    let same = passes
                        .last()
                        .is_some_and(|(b, _)| buffer.is_none_or(|n| n == *b));
                    if !same {
                        passes.push((buffer.unwrap_or(0), Vec::new()));
                    }
                    let list = &mut passes.last_mut().unwrap().1;
                    match (list.last_mut(), &draw) {
                        (Some(Draw::Tris(_, end, k)), Draw::Tris(s, e, k2))
                            if *end == *s && k == k2 =>
                        {
                            *end = *e;
                        }
                        _ => list.push(draw),
                    }
                }
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("voodoo2 render"),
                    layout: &r.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.tex.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.pal.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.states.buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.tris.buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: r.fills.buf.as_entire_binding(),
                        },
                    ],
                });
                for (buffer, draws) in &passes {
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("voodoo2"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &r.color_views[*buffer],
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &r.depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    pass.set_bind_group(0, &bind, &[]);
                    for d in draws {
                        match *d {
                            Draw::Tris(s, e, key) => {
                                pass.set_pipeline(&r.pipelines[&key]);
                                pass.draw(s * 3..e * 3, 0..1);
                            }
                            Draw::Fill(f, color) => {
                                pass.set_pipeline(if color {
                                    &r.fill_color
                                } else {
                                    &r.fill_depth
                                });
                                pass.draw(0..6, f..f + 1);
                            }
                        }
                    }
                }
            }
        }
        queue.submit([enc.finish()]);
        self.ops.clear();
        self.records.clear();
        self.rects.clear();
        self.fills.clear();
        self.state_words.clear();
        self.last_state = None;
    }

    /// A buffer from the GPU.
    fn download(&mut self, target: Target) -> Vec<u16> {
        let mut enc = self.device.create_command_encoder(&Default::default());
        let bytes = match &self.imp {
            Imp::Compute(c) => {
                let (src, offset) = match target {
                    Target::Color(b) => (&c.color, (b % 3) as u64 * PIXELS as u64 * 4),
                    Target::Aux => (&c.aux, 0),
                };
                enc.copy_buffer_to_buffer(src, offset, &self.staging, 0, PIXELS as u64 * 4);
                4
            }
            Imp::Render(r) => {
                let (texture, bpp) = match target {
                    Target::Color(b) => (&r.colors[b % 3], 4),
                    Target::Aux => (&r.depth, 2),
                };
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &self.staging,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(BUF * bpp),
                            rows_per_image: None,
                        },
                    },
                    wgpu::Extent3d {
                        width: BUF,
                        height: BUF,
                        depth_or_array_layers: 1,
                    },
                );
                bpp
            }
        };
        self.queue.submit([enc.finish()]);
        let size = PIXELS as u64 * u64::from(bytes);
        let slice = self.staging.slice(..size);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("voodoo2 readback"));
        let _ = self.device.poll(wgpu::PollType::Wait);
        let out = {
            let data = slice.get_mapped_range();
            match (&self.imp, target, bytes) {
                (Imp::Render(_), Target::Color(_), _) => data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| {
                        (u16::from(p[0]) >> 3) << 11
                            | (u16::from(p[1]) >> 2) << 5
                            | u16::from(p[2]) >> 3
                    })
                    .collect(),
                (_, _, 2) => data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_le_bytes(*p))
                    .collect(),
                _ => data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect(),
            }
        };
        self.staging.unmap();
        out
    }

    /// A buffer to the GPU.
    fn upload(&mut self, target: Target, pixels: &[u16]) {
        match &self.imp {
            Imp::Compute(c) => {
                let words: Vec<u32> = pixels.iter().map(|&p| u32::from(p)).collect();
                let (dst, offset) = match target {
                    Target::Color(b) => (&c.color, (b % 3) as u64 * PIXELS as u64 * 4),
                    Target::Aux => (&c.aux, 0),
                };
                self.queue
                    .write_buffer(dst, offset, bytemuck::cast_slice(&words));
            }
            Imp::Render(r) => {
                let (texture, bytes): (&wgpu::Texture, Vec<u8>) = match target {
                    Target::Color(b) => (
                        &r.colors[b % 3],
                        pixels
                            .iter()
                            .flat_map(|&p| {
                                let (r5, g6, b5) = (p >> 11, p >> 5 & 63, p & 31);
                                [
                                    (r5 << 3 | r5 >> 2) as u8,
                                    (g6 << 2 | g6 >> 4) as u8,
                                    (b5 << 3 | b5 >> 2) as u8,
                                    255,
                                ]
                            })
                            .collect(),
                    ),
                    Target::Aux => (
                        &r.depth,
                        pixels.iter().flat_map(|p| p.to_le_bytes()).collect(),
                    ),
                };
                let bpp = (bytes.len() / PIXELS) as u32;
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(BUF * bpp),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: BUF,
                        height: BUF,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }
}

impl Voodoo2Rasterizer for GpuRaster {
    fn backend(&self) -> RasterBackend {
        match self.imp {
            Imp::Render(_) => RasterBackend::GpuRender,
            Imp::Compute(_) => RasterBackend::GpuCompute,
        }
    }

    fn describe(&self) -> String {
        format!("{} on {}", self.backend().name(), self.adapter)
    }

    fn triangle(&mut self, tri: &TriangleSetup, state: &State) {
        let s = self.state_index(state);
        let t = (self.records.len() / TRI_FLOATS) as u32;
        self.records.extend_from_slice(&tri.record(s));
        // The rows it lands on, after the flip.
        let [x0, x1, y0, y1] = tri.bounds;
        let (y0, y1) = if state[S_FBZ] & 1 << 17 != 0 {
            let h = state[S_FLIP_H] as i32;
            (h - (y1 - 1), h - y0 + 1)
        } else {
            (y0, y1)
        };
        let c = |v: i32| v.clamp(0, BUF as i32) as u32;
        self.rects.push([c(x0), c(x1), c(y0), c(y1)]);
        self.ops.push(Op::Tri(t));
        self.cache = Default::default();
    }

    fn fill(&mut self, target: Target, rect: [u32; 4], value: u16) {
        let rect = rect.map(|v| v.min(BUF));
        self.fills.push(Fill {
            target,
            rect,
            value,
        });
        self.ops.push(Op::Fill(self.fills.len() as u32 - 1));
        self.cache[target.index()] = None;
    }

    fn texture(&mut self, tmu: usize, addr: usize, bytes: &[u8]) {
        self.flush();
        self.queue.write_buffer(
            &self.tex,
            (tmu as u64 % 2) * self.tex_bytes + addr as u64,
            bytes,
        );
    }

    fn palette(&mut self, tmu: usize, palette: &[u32]) {
        self.flush();
        self.queue.write_buffer(
            &self.pal,
            (tmu as u64 % 2) * 1024,
            bytemuck::cast_slice(palette),
        );
    }

    fn read(&mut self, target: Target) -> &[u16] {
        let i = target.index();
        if self.cache[i].is_none() {
            self.flush();
            let pixels = self.download(target);
            self.cache[i] = Some(pixels);
        }
        self.cache[i].as_deref().unwrap_or(&[])
    }

    fn replace(&mut self, target: Target, pixels: &[u16]) {
        self.flush();
        self.upload(target, pixels);
        self.cache[target.index()] = Some(pixels.to_vec());
    }

    fn swap(&mut self) {
        self.flush();
        let _ = self.device.poll(wgpu::PollType::Poll);
    }
}
