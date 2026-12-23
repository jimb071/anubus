//! The VSA-100's (Voodoo4/5) host-GPU rasterisers through wgpu (feature
//! `gpu`). The card draws into its own memory: colour and depth buffers
//! anywhere in it, linear or tiled, at 16 or 32 bits a pixel, and
//! textures read from it. So the GPU keeps a copy of that memory (a
//! storage buffer; [`super::raster::VsaMirror`] keeps the two copies in
//! step), and both backends draw into it with the card's addressing:
//!
//! - [`RasterBackend::GpuCompute`]: one invocation a destination pixel
//!   walks a run of triangles in order and runs `pixel_out` against the
//!   memory itself (`vsa.wgsl`'s `vsa_raster`).
//! - [`RasterBackend::GpuRender`]: a run of triangles drawing into one
//!   pair of buffers goes through the host's rasteriser, depth test and
//!   blender into an RGBA8 colour target and a Depth32Float depth target:
//!   the run's rectangle of the buffers is unpacked into them first
//!   (`vsa_render.wgsl`) and packed back into the memory later
//!   (`vsa.wgsl`'s `vsa_pack`). The targets stay ahead of the memory
//!   from one run to the next while the runs draw into the same buffers
//!   ([`Live`]): they are packed back when the buffers change, before a
//!   fill, before the host's copy of those bytes goes up, and before a
//!   download. Fills go through the compute shader.
//!
//! Work is queued in the guest's order and sent when the mirror needs the
//! memory to be current (before the host's pages go up, before a palette
//! changes, before a download) or at a swap.

use super::gpu::{blend_factor, compare, storage, Grow};
use super::raster::{
    RasterBackend, State, TriangleSetup, VsaRasterizer, STATE_WORDS, S_ALPHA, S_AUX_ADDR,
    S_AUX_STRIDE, S_COL_ADDR, S_COL_STRIDE, S_FBZ, S_FLIP_H, S_RENDER, S_SLI, TRI_FLOATS,
};
use std::collections::HashMap;

/// Pixels a side the card draws in.
const EXTENT: u32 = 2048;
/// Dynamic-offset alignment of the parameters of each run.
const PARAM_STRIDE: u64 = 256;
const PARAM_WORDS: usize = (PARAM_STRIDE / 4) as usize;

const COMMON: &str = include_str!("common.wgsl");
const VSA_COMMON: &str = include_str!("vsa_common.wgsl");
const VSA_COMPUTE: &str = include_str!("vsa.wgsl");
const VSA_RENDER: &str = include_str!("vsa_render.wgsl");

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy)]
enum Op {
    /// A triangle (its index) and the pixels it may write.
    Tri(u32, [u32; 4]),
    /// A fill: its state and rectangle.
    Fill(u32, [u32; 4]),
}

/// What is sent: a run of triangles drawing into one pair of buffers, or
/// a fill.
struct Run {
    tris: Option<(u32, u32)>,
    state: u32,
    rect: [u32; 4],
    /// Bit 0: a triangle writes colour; bit 1: depth.
    flags: u32,
}

/// The render backend's targets while they hold a rectangle of a pair of
/// buffers: runs into the same buffers draw on without unpacking, and
/// the memory gets the pixels back only when something needs them there.
struct Live {
    /// The state of the first run: the buffers, their format.
    state: State,
    rect: [u32; 4],
    /// What the memory does not have yet: bit 0 colour, bit 1 depth.
    flags: u32,
    /// The bytes of memory under the rectangle: the colour buffer's and
    /// the auxiliary buffer's.
    spans: [(u64, u64); 2],
}

/// One pass of a submission; the first number is its parameter block.
enum Step {
    /// A compute dispatch over the rectangle: the fill, or (the compute
    /// backend) a run of triangles.
    Compute(usize, bool, [u32; 4]),
    /// The rectangle of the buffers into the targets.
    Unpack(usize, [u32; 4]),
    /// Triangles `start..end` within the rectangle.
    Draw(usize, u32, u32, [u32; 4]),
    /// The rectangle of the targets back into the memory.
    Pack(usize, [u32; 4]),
}

struct Render {
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    /// The targets, for `vsa_pack`.
    targets: wgpu::BindGroup,
    pack: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    pipelines: HashMap<u32, wgpu::RenderPipeline>,
    unpack: wgpu::RenderPipeline,
}

pub struct VsaGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    kind: RasterBackend,
    mem: wgpu::Buffer,
    mem_bytes: u64,
    pal: wgpu::Buffer,
    states: Grow,
    tris: Grow,
    params: Grow,
    staging: Option<wgpu::Buffer>,
    compute_layout: wgpu::BindGroupLayout,
    params_layout: wgpu::BindGroupLayout,
    raster: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    render: Option<Box<Render>>,
    /// What is queued: states (deduplicated against the last), triangle
    /// records and the order.
    state_words: Vec<u32>,
    last_state: Option<State>,
    records: Vec<f32>,
    ops: Vec<Op>,
    /// The render backend: what its targets hold.
    live: Option<Live>,
    /// The render backend: rectangles unpacked and packed, and runs of
    /// triangles drawn, so far.
    copies: (u64, u64, u64),
    /// The adapter's name and API.
    adapter: String,
}

/// What a render pipeline depends on in the state: blending and its
/// factors (colour and alpha), the depth function (7 when not testing),
/// depth and colour writes, and 32 bits a pixel (alpha written).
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
    let deep = s[S_RENDER] & 3 == 2;
    u32::from(blend)
        | factors << 1
        | func << 17
        | u32::from(zwrite) << 20
        | (fbz >> 9 & 1) << 21
        | u32::from(deep) << 22
}

/// An alpha blend factor code (`alphaMode` bits 19-16 and 23-20).
fn alpha_factor(f: u32) -> wgpu::BlendFactor {
    use wgpu::BlendFactor as B;
    match f {
        1 => B::SrcAlpha,
        3 => B::DstAlpha,
        4 => B::One,
        5 => B::OneMinusSrcAlpha,
        7 => B::OneMinusDstAlpha,
        _ => B::Zero,
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

/// Whether two states draw into the same buffers the same way (with
/// scan-line interleaving the same lines, flipped the same way: the
/// render backend's targets then hold the picture's lines).
/// The bytes of memory a buffer's rows `y0..y1`, pixels `x0..x1` span
/// (whole tile rows when tiled); all of the memory when they run past
/// its end and wrap.
fn span(state: &State, addr: usize, stride: usize, rect: [u32; 4], mem_bytes: u64) -> (u64, u64) {
    let [x0, x1, y0, y1] = rect.map(u64::from);
    if x0 >= x1 || y0 >= y1 {
        return (0, 0);
    }
    let bytes = if state[S_RENDER] & 3 == 2 { 4 } else { 2 };
    let base = u64::from(state[addr] & 0x3FF_FFFF);
    let s = u64::from(state[stride]);
    let (lo, hi) = if s & 0x8000 != 0 {
        let row = (s & 0x7F) * 4096;
        (base + (y0 >> 5) * row, base + ((y1 - 1) >> 5) * row + row)
    } else {
        let line = s & 0x3FFF;
        (
            base + y0 * line + x0 * bytes,
            base + (y1 - 1) * line + x1 * bytes,
        )
    };
    if hi > mem_bytes {
        (0, mem_bytes)
    } else {
        (lo, hi)
    }
}

/// Add a parameter block: its number.
fn param(params: &mut Vec<u32>, tris: (u32, u32), r: [u32; 4], state: u32, flags: u32) -> usize {
    let n = params.len() / PARAM_WORDS;
    params.resize((n + 1) * PARAM_WORDS, 0);
    params[n * PARAM_WORDS..n * PARAM_WORDS + 8]
        .copy_from_slice(&[tris.0, tris.1, r[0], r[2], r[1], r[3], state, flags]);
    n
}

/// The targets back into the memory, if they are ahead of it: the step,
/// with the targets' state added to `words`.
fn pack(words: &mut Vec<u32>, steps: &mut Vec<Step>, params: &mut Vec<u32>, l: &mut Live) {
    if l.flags != 0 {
        words.extend_from_slice(&l.state);
        let s = (words.len() / STATE_WORDS - 1) as u32;
        steps.push(Step::Pack(
            param(params, (0, 0), l.rect, s, l.flags),
            l.rect,
        ));
        l.flags = 0;
    }
}

fn same_target(a: &[u32], b: &[u32]) -> bool {
    let sli =
        |s: &[u32]| (s[S_SLI] & 1 << 26 != 0).then(|| (s[S_SLI], s[S_FBZ] & 1 << 17, s[S_FLIP_H]));
    [S_RENDER, S_COL_ADDR, S_COL_STRIDE, S_AUX_ADDR, S_AUX_STRIDE]
        .iter()
        .all(|&k| a[k] == b[k] || (k == S_RENDER && a[k] & 3 == b[k] & 3))
        && sli(a) == sli(b)
}

impl VsaGpu {
    pub fn new(kind: RasterBackend, mem_bytes: usize) -> Result<VsaGpu, String> {
        let want = (mem_bytes as u64).next_multiple_of(4).max(4);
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
                let mut limits = wgpu::Limits::default()
                    .using_resolution(adapter.limits())
                    .using_alignment(adapter.limits());
                let have = adapter.limits();
                if u64::from(have.max_storage_buffer_binding_size) < want
                    || have.max_buffer_size < want
                {
                    return Err(format!(
                        "the GPU cannot hold the card's {} MB in one buffer",
                        mem_bytes >> 20
                    ));
                }
                limits.max_storage_buffer_binding_size = limits
                    .max_storage_buffer_binding_size
                    .max(want.min(u64::from(u32::MAX)) as u32);
                limits.max_buffer_size = limits.max_buffer_size.max(want);
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                        label: Some("vsa100"),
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
        let mut made = Self::build(kind, device, queue, want);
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
        mem_bytes: u64,
    ) -> VsaGpu {
        use wgpu::BufferUsages as U;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let mem = buffer(
            "vsa100 memory",
            mem_bytes,
            U::STORAGE | U::COPY_DST | U::COPY_SRC,
        );
        let pal = buffer("vsa100 palettes", 2 * 256 * 4, U::STORAGE | U::COPY_DST);
        let head = format!("const VRAM_BYTES: u32 = {mem_bytes}u;\n{VSA_COMMON}\n");
        let c = wgpu::ShaderStages::COMPUTE;
        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vsa100 compute"),
            entries: &[
                storage(0, false, c),
                storage(1, true, c),
                storage(2, true, c),
                storage(3, true, c),
            ],
        });
        let all = wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::VERTEX_FRAGMENT;
        let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vsa100 params"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: all,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(32),
                },
                count: None,
            }],
        });
        let targets_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vsa100 targets"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: c,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: c,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vsa100 compute"),
            source: wgpu::ShaderSource::Wgsl(format!("{head}{VSA_COMPUTE}\n{COMMON}").into()),
        });
        let pipeline = |entry: &str, layouts: &[&wgpu::BindGroupLayout]| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: layouts,
                push_constant_ranges: &[],
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let raster = pipeline("vsa_raster", &[&compute_layout, &params_layout]);
        let fill = pipeline("vsa_fill", &[&compute_layout, &params_layout]);
        let render = (kind == RasterBackend::GpuRender).then(|| {
            let pack = pipeline(
                "vsa_pack",
                &[&compute_layout, &params_layout, &targets_layout],
            );
            Box::new(Self::render(
                &device,
                &head,
                &params_layout,
                &targets_layout,
                pack,
            ))
        });
        VsaGpu {
            states: Grow::new(&device, "vsa100 states", U::STORAGE | U::COPY_DST),
            tris: Grow::new(&device, "vsa100 triangles", U::STORAGE | U::COPY_DST),
            params: Grow::new(&device, "vsa100 params", U::UNIFORM | U::COPY_DST),
            device,
            queue,
            kind,
            mem,
            mem_bytes,
            pal,
            staging: None,
            compute_layout,
            params_layout,
            raster,
            fill,
            render,
            state_words: Vec::new(),
            last_state: None,
            records: Vec::new(),
            ops: Vec::new(),
            live: None,
            copies: (0, 0, 0),
            adapter: String::new(),
        }
    }

    fn render(
        device: &wgpu::Device,
        head: &str,
        params_layout: &wgpu::BindGroupLayout,
        targets_layout: &wgpu::BindGroupLayout,
        pack: wgpu::ComputePipeline,
    ) -> Render {
        use wgpu::TextureUsages as T;
        let texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: EXTENT,
                    height: EXTENT,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: T::RENDER_ATTACHMENT | T::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let color = texture("vsa100 colour", COLOR);
        let depth = texture("vsa100 depth", DEPTH);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let targets = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vsa100 targets"),
            layout: targets_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vsa100 render"),
            entries: &[
                storage(0, true, vf),
                storage(1, true, vf),
                storage(2, true, vf),
                storage(3, true, vf),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vsa100 render"),
            bind_group_layouts: &[&layout, params_layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vsa100 render"),
            source: wgpu::ShaderSource::Wgsl(format!("{head}{VSA_RENDER}\n{COMMON}").into()),
        });
        let unpack = Self::pipeline(
            device,
            &pipeline_layout,
            &module,
            ("vs_rect", "fs_unpack"),
            None,
            (wgpu::CompareFunction::Always, true),
            wgpu::ColorWrites::ALL,
        );
        Render {
            color_view,
            depth_view,
            targets,
            pack,
            layout,
            pipeline_layout,
            module,
            pipelines: HashMap::new(),
            unpack,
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
            label: Some("vsa100"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(entries.0),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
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
                    format: COLOR,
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
        let deep = key >> 22 & 1 != 0;
        let blend = (key & 1 != 0).then(|| {
            let (sf, df) = (key >> 1 & 0xF, key >> 5 & 0xF);
            let (saf, daf) = (key >> 9 & 0xF, key >> 13 & 0xF);
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: blend_factor(sf, true),
                    dst_factor: blend_factor(df, false),
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: alpha_factor(saf),
                    dst_factor: alpha_factor(daf),
                    operation: wgpu::BlendOperation::Add,
                },
            }
        });
        // At 16 bits a pixel the target's alpha stays 255 (the
        // blender's destination alpha, as the model has it).
        let writes = match (key >> 21 & 1 != 0, deep) {
            (false, _) => wgpu::ColorWrites::empty(),
            (true, true) => wgpu::ColorWrites::ALL,
            (true, false) => wgpu::ColorWrites::COLOR,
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

    fn state(&self, s: u32) -> &[u32] {
        let s = s as usize;
        &self.state_words[s * STATE_WORDS..(s + 1) * STATE_WORDS]
    }

    fn tri_state(&self, t: u32) -> u32 {
        self.records[t as usize * TRI_FLOATS + 42].to_bits()
    }

    /// The queue as runs: triangles in a row that draw into the same
    /// buffers go together (they may not overlap a texture another of the
    /// run draws into: a run is sent as one dispatch or pass).
    fn runs(&self) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for op in &self.ops {
            match *op {
                Op::Tri(t, r) => {
                    let s = self.tri_state(t);
                    let fbz = self.state(s)[S_FBZ];
                    let flags = fbz >> 9 & 1 | (fbz >> 10 & 1) << 1;
                    if let Some(run) = runs.last_mut() {
                        if let Some((_, end)) = run.tris.as_mut() {
                            if *end == t && same_target(self.state(run.state), self.state(s)) {
                                *end = t + 1;
                                let q = &mut run.rect;
                                *q = [
                                    q[0].min(r[0]),
                                    q[1].max(r[1]),
                                    q[2].min(r[2]),
                                    q[3].max(r[3]),
                                ];
                                run.flags |= flags;
                                continue;
                            }
                        }
                    }
                    runs.push(Run {
                        tris: Some((t, t + 1)),
                        state: s,
                        rect: r,
                        flags,
                    });
                }
                Op::Fill(s, r) => runs.push(Run {
                    tris: None,
                    state: s,
                    rect: r,
                    flags: 0,
                }),
            }
        }
        runs
    }

    /// The compute shaders' memory, palettes, states and triangles.
    fn compute_bind(&self) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vsa100 compute"),
            layout: &self.compute_layout,
            entries: &[
                entry(0, &self.mem),
                entry(1, &self.pal),
                entry(2, &self.states.buf),
                entry(3, &self.tris.buf),
            ],
        })
    }

    /// The parameter blocks, one chosen by a dynamic offset.
    fn params_bind(&self) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vsa100 params"),
            layout: &self.params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.params.buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(32),
                }),
            }],
        })
    }

    /// The passes that draw `runs`, their parameter blocks, and what the
    /// render backend's targets hold after them. A state the packing of
    /// the targets needs is added to the queued ones.
    fn plan(&mut self, runs: &[Run]) -> (Vec<Step>, Vec<u32>) {
        let mut steps = Vec::new();
        let mut params: Vec<u32> = Vec::new();
        let empty = |r: [u32; 4]| r[1] <= r[0] || r[3] <= r[2];
        if self.render.is_none() {
            for run in runs.iter().filter(|run| !empty(run.rect)) {
                let tris = run.tris.unwrap_or((0, 0));
                let n = param(&mut params, tris, run.rect, run.state, run.flags);
                steps.push(Step::Compute(n, run.tris.is_some(), run.rect));
            }
            return (steps, params);
        }
        let mut live = self.live.take();
        for run in runs.iter().filter(|run| !empty(run.rect)) {
            let r = run.rect;
            let Some((start, end)) = run.tris else {
                // The fill writes the memory: it must be current, and the
                // targets are behind it afterwards.
                if let Some(mut l) = live.take() {
                    pack(&mut self.state_words, &mut steps, &mut params, &mut l);
                }
                let n = param(&mut params, (0, 0), r, run.state, 0);
                steps.push(Step::Compute(n, false, r));
                continue;
            };
            let state: State = self.state(run.state).try_into().expect("a whole state");
            if let Some(mut l) = live.take_if(|l| !same_target(&l.state, &state)) {
                pack(&mut self.state_words, &mut steps, &mut params, &mut l);
            }
            let l = live.get_or_insert(Live {
                state,
                rect: [0; 4],
                flags: 0,
                spans: [(0, 0); 2],
            });
            let q = l.rect;
            if !(q[0] <= r[0] && r[1] <= q[1] && q[2] <= r[2] && r[3] <= q[3]) {
                // The targets take more of the buffers: what they hold
                // goes back first, then all of the larger rectangle in.
                pack(&mut self.state_words, &mut steps, &mut params, l);
                if !empty(q) {
                    l.rect = [
                        q[0].min(r[0]),
                        q[1].max(r[1]),
                        q[2].min(r[2]),
                        q[3].max(r[3]),
                    ];
                } else {
                    l.rect = r;
                }
                let n = param(&mut params, (0, 0), l.rect, run.state, 0);
                steps.push(Step::Unpack(n, l.rect));
            }
            // (A draw reads no parameters, but the layout wants a block.)
            let n = param(&mut params, (start, end), r, run.state, run.flags);
            steps.push(Step::Draw(n, start, end, r));
            l.flags |= run.flags;
            if state[S_SLI] & 1 << 26 != 0 {
                // With scan-line interleaving the targets hold the
                // picture's lines, not the buffers' rows: not kept.
                pack(&mut self.state_words, &mut steps, &mut params, l);
                live = None;
            }
        }
        if let Some(l) = live.as_mut() {
            l.spans = [
                span(&l.state, S_COL_ADDR, S_COL_STRIDE, l.rect, self.mem_bytes),
                span(&l.state, S_AUX_ADDR, S_AUX_STRIDE, l.rect, self.mem_bytes),
            ];
        }
        self.live = live;
        (steps, params)
    }

    /// Send what is queued.
    fn send(&mut self) {
        if self.ops.is_empty() {
            return;
        }
        let runs = self.runs();
        let (steps, params) = self.plan(&runs);
        self.submit(&steps, &params);
        self.ops.clear();
        self.records.clear();
        self.state_words.clear();
        self.last_state = None;
    }

    /// Whether bytes `lo..hi` of the memory are under the rectangle the
    /// render backend's targets hold.
    fn covers(&self, lo: u64, hi: u64) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.spans.iter().any(|&(a, b)| a < hi && lo < b))
    }

    /// The render backend's targets back into the memory, if they are
    /// ahead of it (nothing may be queued).
    fn resolve(&mut self) {
        let Some(l) = self.live.as_mut().filter(|l| l.flags != 0) else {
            return;
        };
        let [x0, x1, y0, y1] = l.rect;
        let mut params = vec![0u32; PARAM_WORDS];
        params[..8].copy_from_slice(&[0, 0, x0, y0, x1, y1, 0, l.flags]);
        let rect = l.rect;
        l.flags = 0;
        self.state_words = l.state.to_vec();
        self.submit(&[Step::Pack(0, rect)], &params);
        self.state_words.clear();
        self.last_state = None;
    }

    /// Run `steps` with the queued states and triangles.
    fn submit(&mut self, steps: &[Step], params: &[u32]) {
        if steps.is_empty() {
            return;
        }
        let (device, queue) = (&self.device, &self.queue);
        self.states
            .put(device, queue, bytemuck::cast_slice(&self.state_words));
        self.tris
            .put(device, queue, bytemuck::cast_slice(&self.records));
        self.params.put(device, queue, bytemuck::cast_slice(params));
        if let Some(r) = self.render.as_mut() {
            for step in steps {
                if let Step::Draw(_, start, end, _) = *step {
                    for t in start..end {
                        let s = self.records[t as usize * TRI_FLOATS + 42].to_bits() as usize;
                        let state: &State = self.state_words
                            [s * STATE_WORDS..(s + 1) * STATE_WORDS]
                            .try_into()
                            .unwrap();
                        Self::ensure_pipeline(device, r, pipeline_key(state));
                    }
                }
            }
        }
        let compute_bind = self.compute_bind();
        let params_bind = self.params_bind();
        let render_bind = self.render.as_ref().map(|r| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("vsa100 render"),
                layout: &r.layout,
                entries: &[
                    entry(0, &self.mem),
                    entry(1, &self.pal),
                    entry(2, &self.states.buf),
                    entry(3, &self.tris.buf),
                ],
            })
        });
        let offset = |n: usize| [(n as u64 * PARAM_STRIDE) as u32];
        let groups = |r: [u32; 4]| ((r[1] - r[0]).div_ceil(8), (r[3] - r[2]).div_ceil(8));
        let key = |t: u32| {
            let s = self.records[t as usize * TRI_FLOATS + 42].to_bits() as usize;
            let state: &State = self.state_words[s * STATE_WORDS..(s + 1) * STATE_WORDS]
                .try_into()
                .unwrap();
            pipeline_key(state)
        };
        let mut enc = device.create_command_encoder(&Default::default());
        for step in steps {
            match *step {
                Step::Compute(n, tris, rect) => {
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(if tris { &self.raster } else { &self.fill });
                    pass.set_bind_group(0, &compute_bind, &[]);
                    pass.set_bind_group(1, &params_bind, &offset(n));
                    let (gx, gy) = groups(rect);
                    pass.dispatch_workgroups(gx, gy, 1);
                }
                Step::Pack(n, rect) => {
                    let r = self.render.as_ref().expect("the render backend");
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&r.pack);
                    pass.set_bind_group(0, &compute_bind, &[]);
                    pass.set_bind_group(1, &params_bind, &offset(n));
                    pass.set_bind_group(2, &r.targets, &[]);
                    let (gx, gy) = groups(rect);
                    pass.dispatch_workgroups(gx, gy, 1);
                    self.copies.1 += 1;
                }
                Step::Unpack(n, rect) | Step::Draw(n, _, _, rect) => {
                    let r = self.render.as_ref().expect("the render backend");
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("vsa100"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &r.color_view,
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
                    let [x0, x1, y0, y1] = rect;
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                    pass.set_bind_group(0, render_bind.as_ref().expect("made above"), &[]);
                    pass.set_bind_group(1, &params_bind, &offset(n));
                    let Step::Draw(_, start, end, _) = *step else {
                        pass.set_pipeline(&r.unpack);
                        pass.draw(0..6, 0..1);
                        self.copies.0 += 1;
                        continue;
                    };
                    self.copies.2 += 1;
                    let mut t = start;
                    while t < end {
                        let k = key(t);
                        let mut e = t + 1;
                        while e < end && key(e) == k {
                            e += 1;
                        }
                        pass.set_pipeline(&r.pipelines[&k]);
                        pass.draw(t * 3..e * 3, 0..1);
                        t = e;
                    }
                }
            }
        }
        queue.submit([enc.finish()]);
    }

    /// A readback buffer of at least `size` bytes.
    fn staging(&mut self, size: u64) -> wgpu::Buffer {
        let size = size.max(4).next_power_of_two();
        if self.staging.as_ref().is_none_or(|b| b.size() < size) {
            self.staging = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("vsa100 readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        self.staging.clone().expect("made above")
    }
}

impl VsaRasterizer for VsaGpu {
    fn backend(&self) -> RasterBackend {
        self.kind
    }

    fn describe(&self) -> String {
        format!("{} on {}", self.kind.name(), self.adapter)
    }

    fn triangle(&mut self, tri: &TriangleSetup, state: &State, rect: [u32; 4]) {
        let s = self.state_index(state);
        let t = (self.records.len() / TRI_FLOATS) as u32;
        self.records.extend_from_slice(&tri.record(s));
        let mut rect = rect;
        if self.render.is_some() && state[S_SLI] & 1 << 26 != 0 {
            // The targets hold the picture's lines, not the buffers' rows.
            rect[2] = tri.bounds[2].max(0) as u32;
            rect[3] = tri.bounds[3].max(0) as u32;
        }
        self.ops.push(Op::Tri(t, rect.map(|v| v.min(EXTENT))));
    }

    fn fill(&mut self, state: &State, rect: [u32; 4]) {
        let s = self.state_index(state);
        self.ops.push(Op::Fill(s, rect.map(|v| v.min(EXTENT))));
    }

    fn palette(&mut self, tmu: usize, palette: &[u32]) {
        self.send();
        self.queue.write_buffer(
            &self.pal,
            (tmu as u64 % 2) * 1024,
            bytemuck::cast_slice(&palette[..palette.len().min(256)]),
        );
    }

    fn upload(&mut self, addr: usize, bytes: &[u8]) {
        let addr = addr as u64;
        if addr >= self.mem_bytes {
            return;
        }
        let n = (bytes.len() as u64).min(self.mem_bytes - addr) & !3;
        // (The mirror sends what is queued before the host's pages go up.)
        self.send();
        // The host's copy of bytes the targets hold: they go back first
        // (their own submission: a buffer write lands before the next),
        // and are behind the memory afterwards.
        if self.covers(addr, addr + n) {
            self.resolve();
            self.live = None;
        }
        if n > 0 {
            self.queue
                .write_buffer(&self.mem, addr, &bytes[..n as usize]);
        }
    }

    fn download(&mut self, ranges: &[(usize, usize)], mem: &mut [u8]) {
        self.send();
        // The targets go back when the bytes asked for are theirs (the
        // rest of the memory is current).
        if ranges.iter().any(|&(a, b)| self.covers(a as u64, b as u64)) {
            self.resolve();
        }
        let ranges: Vec<(u64, u64)> = ranges
            .iter()
            .map(|&(a, b)| {
                let b = (b as u64).min(self.mem_bytes).min(mem.len() as u64);
                (a as u64 & !3, b & !3)
            })
            .filter(|(a, b)| a < b)
            .collect();
        let total: u64 = ranges.iter().map(|(a, b)| b - a).sum();
        if total == 0 {
            return;
        }
        let staging = self.staging(total);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let mut at = 0;
        for &(a, b) in &ranges {
            enc.copy_buffer_to_buffer(&self.mem, a, &staging, at, b - a);
            at += b - a;
        }
        self.queue.submit([enc.finish()]);
        let slice = staging.slice(..total);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("vsa100 readback"));
        let _ = self.device.poll(wgpu::PollType::Wait);
        {
            let data = slice.get_mapped_range();
            let mut at = 0;
            for &(a, b) in &ranges {
                let n = (b - a) as usize;
                mem[a as usize..b as usize].copy_from_slice(&data[at..at + n]);
                at += n;
            }
        }
        staging.unmap();
    }

    fn flush(&mut self) {
        // (The render backend's targets stay ahead of the memory: a
        // download brings them back.)
        self.send();
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    fn copies(&self) -> (u64, u64, u64) {
        self.copies
    }
}
