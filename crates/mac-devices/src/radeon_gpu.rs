//! The Radeon's 3D on the host GPU through wgpu (feature `gpu`): see
//! `radeon_raster` for where it stands and `radeon.wgsl` for the shaders.
//!
//! The GPU keeps a copy of all of video RAM (a storage buffer). Triangles
//! drawing into one target and depth buffer go through the host's
//! rasteriser, depth test and blender into a 2048x2048 RGBA8 colour
//! target and a Depth32Float depth target: the rectangle they cover is
//! unpacked from video RAM into those first, and packed back later. The
//! targets stay ahead of video RAM from one draw to the next while the
//! draws use the same target and depth buffer ([`Live`]); they are packed
//! back when the target changes, before a fill over them, before a
//! texture is read from them, before the host's copy of those bytes goes
//! up, and before a download. (The VSA-100's `vsa_gpu` works the same
//! way.)
//!
//! Work is queued in the guest's order and sent when the copy must be
//! current (an upload or a download) or on `flush`.

use crate::anubus_gfx::raster3d::{Format, State, WinTriangle};
use crate::radeon_raster::{
    compare_code, encode_state, encode_triangle, factor_code, Radeon3dGpu, EXTENT, STATE_WORDS,
    S_DEPTH, S_DEPTH_WRITE, S_TARGET, S_TEX, TRI_FLOATS,
};
use std::collections::HashMap;

/// Dynamic-offset alignment of the parameter blocks.
const PARAM_STRIDE: u64 = 256;
const PARAM_WORDS: usize = (PARAM_STRIDE / 4) as usize;

const COMMON: &str = include_str!("radeon.wgsl");
const DRAW: &str = include_str!("radeon_draw.wgsl");
const PACK: &str = include_str!("radeon_pack.wgsl");
const PRESENT: &str = include_str!("radeon_present.wgsl");

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A storage buffer that grows to what it is asked to hold.
struct Grow {
    buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl Grow {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages) -> Grow {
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
    fn put(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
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

fn storage(binding: u32, read_only: bool, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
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

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

/// A target (offset, pitch, format code) and a depth buffer (offset,
/// pitch, bits; bits 0 for none), as a state has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Buffers {
    color: (u32, u32, u32),
    depth: (u32, u32, u32),
}

impl Buffers {
    fn of(w: &[u32]) -> Buffers {
        Buffers {
            color: (w[S_TARGET], w[S_TARGET + 1], w[S_TARGET + 2]),
            depth: (w[S_DEPTH], w[S_DEPTH + 1], w[S_DEPTH + 2]),
        }
    }

    /// Whether a draw with `other`'s buffers can go on in targets holding
    /// these: the same target, and the same depth buffer unless it has
    /// none.
    fn takes(&self, other: &Buffers) -> bool {
        self.color == other.color && (other.depth.2 == 0 || self.depth == other.depth)
    }

    /// The bytes of video RAM under rectangle `r` (`x0, y0, x1, y1`) of
    /// the target and of the depth buffer.
    fn spans(&self, r: [u32; 4]) -> [(u64, u64); 2] {
        let [x0, y0, x1, y1] = r.map(u64::from);
        if x0 >= x1 || y0 >= y1 {
            return [(0, 0); 2];
        }
        let span = |(off, pitch, bytes): (u32, u32, u64)| {
            let (off, pitch) = (u64::from(off), u64::from(pitch));
            (
                off + y0 * pitch + x0 * bytes,
                off + (y1 - 1) * pitch + x1 * bytes,
            )
        };
        let cb = match self.color.2 {
            0..=2 => 4,
            3..=7 => 2,
            _ => 1,
        };
        let depth = if self.depth.2 == 0 {
            (0, 0)
        } else {
            span((self.depth.0, self.depth.1, u64::from(self.depth.2 / 8)))
        };
        [span((self.color.0, self.color.1, cb)), depth]
    }
}

fn overlaps(spans: &[(u64, u64)], lo: u64, hi: u64) -> bool {
    spans.iter().any(|&(a, b)| a < hi && lo < b)
}

/// What the targets hold while they hold a rectangle of a target and
/// depth buffer.
struct Live {
    /// The state words the rectangle was unpacked with.
    state: [u32; STATE_WORDS],
    buffers: Buffers,
    rect: [u32; 4],
    /// What video RAM does not have yet: bit 0 colour, bit 1 depth.
    flags: u32,
    spans: [(u64, u64); 2],
}

#[derive(Clone, Copy)]
enum Op {
    /// Triangles `start..end` with state `s`, covering `rect`.
    Draw(u32, u32, u32, [u32; 4]),
    /// A fill: offset, pitch, bytes a pixel, rectangle, value.
    Fill(u32, u32, u32, [u32; 4], u32),
    /// A copy: the source and destination surfaces (offset, pitch), bytes
    /// a pixel, the source's corner, the destination rectangle.
    Copy([u32; 2], [u32; 2], u32, [u32; 2], [u32; 4]),
    /// Pixels written: offset, pitch, bytes a pixel, rectangle, the first
    /// of its words in `put_words`.
    Put(u32, u32, u32, [u32; 4], u32),
}

/// One pass of a submission; the first number is its parameter block.
enum Step {
    Unpack(usize, [u32; 4]),
    /// The runs `first..end` of [`RadeonGpu::runs`]: triangles
    /// `start..end`, each run of one pipeline key.
    Draw(usize, usize, [u32; 4]),
    Pack(usize, [u32; 4]),
    Fill(usize, [u32; 4]),
    /// A copy's source into the scratch buffer, then from it.
    CopyOut(usize, [u32; 4]),
    CopyIn(usize, [u32; 4]),
    /// `CopyIn` from the put buffer.
    Put(usize, [u32; 4]),
}

pub struct RadeonGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    mem: wgpu::Buffer,
    mem_bytes: u64,
    states: Grow,
    tris: Grow,
    params: Grow,
    staging: Option<wgpu::Buffer>,
    draw_layout: wgpu::BindGroupLayout,
    pack_layout: wgpu::BindGroupLayout,
    params_layout: wgpu::BindGroupLayout,
    targets: wgpu::BindGroup,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    draw_pipeline_layout: wgpu::PipelineLayout,
    draw_module: wgpu::ShaderModule,
    pipelines: HashMap<u32, wgpu::RenderPipeline>,
    unpack: wgpu::RenderPipeline,
    pack: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    copy_out: wgpu::ComputePipeline,
    copy_in: wgpu::ComputePipeline,
    scratch_layout: wgpu::BindGroupLayout,
    /// A copy's pixels between its two passes, one word each.
    scratch: Option<wgpu::Buffer>,
    /// The presentation pass: its layout, pipeline, parameter words and
    /// picture.
    present_layout: wgpu::BindGroupLayout,
    present: wgpu::ComputePipeline,
    present_words: Grow,
    picture: Option<wgpu::Buffer>,
    /// The pixels of queued puts, and the buffer they go up in.
    put_words: Vec<u32>,
    puts: Grow,
    /// What is queued: states (deduplicated against the last), triangle
    /// records, the order.
    state_words: Vec<u32>,
    last_state: Option<[u32; STATE_WORDS]>,
    /// The render pipeline each queued state draws with.
    keys: Vec<u32>,
    records: Vec<f32>,
    ops: Vec<Op>,
    live: Option<Live>,
    /// A submission's passes, their parameter blocks and the runs of
    /// triangles its draws take (planned into these lists, which are kept
    /// from one submission to the next).
    steps: Vec<Step>,
    step_params: Vec<u32>,
    runs: Vec<(u32, u32, u32)>,
    /// Runs of triangles drawn, rectangles unpacked, rectangles packed.
    counts: (u64, u64, u64),
    adapter: String,
}

/// What a render pipeline depends on in a state: blending and its
/// factors, the depth function and write, the channels written.
fn pipeline_key(s: &State) -> u32 {
    let blend = s
        .blend
        .map_or(0, |b| 1 | factor_code(b.src) << 1 | factor_code(b.dst) << 5);
    let (func, write) = s
        .depth
        .map_or((7, false), |d| (compare_code(d.func), d.write));
    blend | func << 9 | u32::from(write) << 12 | color_writes(s).bits() << 13
}

/// The channels a draw writes: the write mask's whole bytes (ARGB8888's
/// alpha, red, green, blue from the top), and no alpha where the target
/// keeps none (it then reads as 1, as `raster3d` reads it).
fn color_writes(s: &State) -> wgpu::ColorWrites {
    use wgpu::ColorWrites as W;
    let m = s.write_mask;
    let mut w = W::empty();
    let byte = |k: u32| m >> (8 * k) & 0xFF != 0;
    match s.target.format {
        Format::Argb8888 | Format::Xrgb8888 => {
            if byte(2) {
                w |= W::RED;
            }
            if byte(1) {
                w |= W::GREEN;
            }
            if byte(0) {
                w |= W::BLUE;
            }
            if byte(3) && s.target.format == Format::Argb8888 {
                w |= W::ALPHA;
            }
        }
        Format::Argb1555 => w = W::ALL,
        _ => w = W::COLOR,
    }
    w
}

fn factor(code: u32) -> wgpu::BlendFactor {
    use wgpu::BlendFactor as B;
    match code {
        0 => B::Zero,
        2 => B::Src,
        3 => B::OneMinusSrc,
        4 => B::SrcAlpha,
        5 => B::OneMinusSrcAlpha,
        6 => B::DstAlpha,
        7 => B::OneMinusDstAlpha,
        8 => B::Dst,
        9 => B::OneMinusDst,
        10 => B::SrcAlphaSaturated,
        _ => B::One,
    }
}

fn compare(code: u32) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    match code {
        0 => C::Never,
        1 => C::Less,
        2 => C::LessEqual,
        3 => C::Equal,
        4 => C::GreaterEqual,
        5 => C::Greater,
        6 => C::NotEqual,
        _ => C::Always,
    }
}

/// Add a parameter block: its number.
fn param(params: &mut Vec<u32>, words: &[u32]) -> usize {
    let n = params.len() / PARAM_WORDS;
    params.resize((n + 1) * PARAM_WORDS, 0);
    params[n * PARAM_WORDS..n * PARAM_WORDS + words.len()].copy_from_slice(words);
    n
}

fn union(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn empty(r: [u32; 4]) -> bool {
    r[0] >= r[2] || r[1] >= r[3]
}

impl RadeonGpu {
    pub fn new(vram_bytes: usize) -> Result<RadeonGpu, String> {
        let want = (vram_bytes as u64).next_multiple_of(4).max(4);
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
                        vram_bytes >> 20
                    ));
                }
                limits.max_storage_buffer_binding_size = limits
                    .max_storage_buffer_binding_size
                    .max(want.min(u64::from(u32::MAX)) as u32);
                limits.max_buffer_size = limits.max_buffer_size.max(want);
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                        label: Some("radeon"),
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
        let mut made = Self::build(device, queue, want);
        made.adapter = format!("{} ({:?})", info.name, info.backend);
        let error = pollster::block_on(made.device.pop_error_scope());
        match error {
            Some(e) => Err(format!("GPU rasteriser: {e}")),
            None => Ok(made),
        }
    }

    fn build(device: wgpu::Device, queue: wgpu::Queue, mem_bytes: u64) -> RadeonGpu {
        use wgpu::BufferUsages as U;
        use wgpu::TextureUsages as T;
        let mem = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("radeon video RAM"),
            size: mem_bytes,
            usage: U::STORAGE | U::COPY_DST | U::COPY_SRC,
            mapped_at_creation: false,
        });
        let head = format!("const VRAM_BYTES: u32 = {mem_bytes}u;\n{COMMON}\n");
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let c = wgpu::ShaderStages::COMPUTE;
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon draw"),
            entries: &[
                storage(0, true, vf),
                storage(1, true, vf),
                storage(2, true, vf),
            ],
        });
        let pack_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon pack"),
            entries: &[storage(0, false, c), storage(1, true, c)],
        });
        let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon params"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: vf | c,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(48),
                },
                count: None,
            }],
        });
        let targets_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon targets"),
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
        let color = texture("radeon colour", COLOR);
        let depth = texture("radeon depth", DEPTH);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let targets = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radeon targets"),
            layout: &targets_layout,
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
        let pack_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("radeon pack"),
            source: wgpu::ShaderSource::Wgsl(format!("{head}{PACK}").into()),
        });
        let compute = |entry: &str, layouts: &[&wgpu::BindGroupLayout]| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: layouts,
                push_constant_ranges: &[],
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &pack_module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pack = compute("pack", &[&pack_layout, &params_layout, &targets_layout]);
        let fill = compute("fill", &[&pack_layout, &params_layout]);
        let scratch_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon copy"),
            entries: &[storage(2, false, c)],
        });
        let copy_out = compute("copy_out", &[&pack_layout, &params_layout, &scratch_layout]);
        let copy_in = compute("copy_in", &[&pack_layout, &params_layout, &scratch_layout]);
        let present_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radeon present"),
            entries: &[
                storage(0, true, c),
                storage(1, false, c),
                storage(2, true, c),
            ],
        });
        let present = {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("radeon present"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "const VRAM_BYTES: u32 = {mem_bytes}u;
{PRESENT}"
                    )
                    .into(),
                ),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("radeon present"),
                bind_group_layouts: &[&present_layout],
                push_constant_ranges: &[],
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("radeon present"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some("present"),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let draw_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("radeon draw"),
            source: wgpu::ShaderSource::Wgsl(format!("{head}{DRAW}").into()),
        });
        let draw_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("radeon draw"),
            bind_group_layouts: &[&draw_layout, &params_layout],
            push_constant_ranges: &[],
        });
        let unpack = Self::pipeline(
            &device,
            &draw_pipeline_layout,
            &draw_module,
            ("vs_rect", "fs_unpack"),
            None,
            (wgpu::CompareFunction::Always, true),
            wgpu::ColorWrites::ALL,
        );
        RadeonGpu {
            states: Grow::new(&device, "radeon states", U::STORAGE | U::COPY_DST),
            tris: Grow::new(&device, "radeon triangles", U::STORAGE | U::COPY_DST),
            puts: Grow::new(&device, "radeon puts", U::STORAGE | U::COPY_DST),
            present_words: Grow::new(&device, "radeon present", U::STORAGE | U::COPY_DST),
            params: Grow::new(&device, "radeon params", U::UNIFORM | U::COPY_DST),
            device,
            queue,
            mem,
            mem_bytes,
            staging: None,
            draw_layout,
            pack_layout,
            params_layout,
            targets,
            color_view,
            depth_view,
            draw_pipeline_layout,
            draw_module,
            pipelines: HashMap::new(),
            unpack,
            pack,
            fill,
            copy_out,
            copy_in,
            scratch_layout,
            scratch: None,
            put_words: Vec::new(),
            present_layout,
            present,
            picture: None,
            state_words: Vec::new(),
            last_state: None,
            keys: Vec::new(),
            records: Vec::new(),
            ops: Vec::new(),
            live: None,
            steps: Vec::new(),
            step_params: Vec::new(),
            runs: Vec::new(),
            counts: (0, 0, 0),
            adapter: String::new(),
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
            label: Some("radeon"),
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
    fn ensure_pipeline(&mut self, key: u32) {
        if self.pipelines.contains_key(&key) {
            return;
        }
        let blend = (key & 1 != 0).then(|| {
            let component = wgpu::BlendComponent {
                src_factor: factor(key >> 1 & 0xF),
                dst_factor: factor(key >> 5 & 0xF),
                operation: wgpu::BlendOperation::Add,
            };
            wgpu::BlendState {
                color: component,
                alpha: component,
            }
        });
        let writes = wgpu::ColorWrites::from_bits_truncate(key >> 13 & 0xF);
        let p = Self::pipeline(
            &self.device,
            &self.draw_pipeline_layout,
            &self.draw_module,
            ("vs_tri", "fs_tri"),
            blend,
            (compare(key >> 9 & 7), key >> 12 & 1 != 0),
            writes,
        );
        self.pipelines.insert(key, p);
    }

    fn state_index(&mut self, words: &[u32; STATE_WORDS]) -> u32 {
        if self.last_state.as_ref() != Some(words) {
            self.state_words.extend_from_slice(words);
            self.last_state = Some(*words);
        }
        (self.state_words.len() / STATE_WORDS - 1) as u32
    }

    /// The byte ranges of video RAM a state's textures read.
    fn texture_spans(w: &[u32]) -> [Option<(u64, u64)>; 2] {
        std::array::from_fn(|n| {
            let b = S_TEX + 8 * n;
            (w[b] != 0).then(|| {
                let off = u64::from(w[b + 1]);
                (off, off + u64::from(w[b + 2]) * u64::from(w[b + 4]).max(1))
            })
        })
    }

    /// The targets back into video RAM if they are ahead of it.
    fn pack_live(l: &mut Live, words: &mut Vec<u32>, steps: &mut Vec<Step>, params: &mut Vec<u32>) {
        if l.flags == 0 {
            return;
        }
        words.extend_from_slice(&l.state);
        let s = (words.len() / STATE_WORDS - 1) as u32;
        let [x0, y0, x1, y1] = l.rect;
        let n = param(params, &[x0, y0, x1, y1, s, l.flags]);
        steps.push(Step::Pack(n, l.rect));
        l.flags = 0;
    }

    /// The passes that do what is queued, with their parameter blocks
    /// (into `steps` and `params`, emptied first; the draws' runs into
    /// `self.runs`). The states the packing needs are added to the queued
    /// ones.
    fn plan(&mut self, steps: &mut Vec<Step>, params: &mut Vec<u32>) {
        steps.clear();
        params.clear();
        self.runs.clear();
        let mut runs = std::mem::take(&mut self.runs);
        let mut live = self.live.take();
        let mut words = std::mem::take(&mut self.state_words);
        let mut ops = std::mem::take(&mut self.ops);
        for op in &ops {
            match *op {
                Op::Fill(offset, pitch, bytes, r, value) => {
                    let (x0, y0, x1, y1) = (r[0], r[1], r[2], r[3]);
                    let lo = u64::from(offset) + u64::from(y0) * u64::from(pitch);
                    let hi = u64::from(offset) + u64::from(y1) * u64::from(pitch);
                    // Video RAM must have the targets' pixels before the
                    // fill, and the targets are behind it afterwards.
                    if let Some(mut l) = live.take_if(|l| overlaps(&l.spans, lo, hi)) {
                        Self::pack_live(&mut l, &mut words, steps, params);
                    }
                    let n = param(params, &[x0, y0, x1, y1, 0, 0, value, bytes, offset, pitch]);
                    steps.push(Step::Fill(n, r));
                }
                Op::Copy(src, dst, bytes, from, r) => {
                    let (w, h) = (r[2] - r[0], r[3] - r[1]);
                    let span = |(o, p): (u32, u32), y0: u32, y1: u32| {
                        let (o, p) = (u64::from(o), u64::from(p));
                        (o + u64::from(y0) * p, o + u64::from(y1) * p)
                    };
                    let (slo, shi) = span((src[0], src[1]), from[1], from[1] + h);
                    let (dlo, dhi) = span((dst[0], dst[1]), r[1], r[3]);
                    // As for a fill: video RAM must have what the targets
                    // hold of either rectangle first.
                    if let Some(mut l) = live
                        .take_if(|l| overlaps(&l.spans, slo, shi) || overlaps(&l.spans, dlo, dhi))
                    {
                        Self::pack_live(&mut l, &mut words, steps, params);
                    }
                    let s_rect = [from[0], from[1], from[0] + w, from[1] + h];
                    let n = param(
                        params,
                        &[
                            s_rect[0], s_rect[1], s_rect[2], s_rect[3], 0, 0, 0, bytes, src[0],
                            src[1],
                        ],
                    );
                    steps.push(Step::CopyOut(n, s_rect));
                    let n = param(
                        params,
                        &[r[0], r[1], r[2], r[3], 0, 0, 0, bytes, dst[0], dst[1]],
                    );
                    steps.push(Step::CopyIn(n, r));
                }
                Op::Put(offset, pitch, bytes, r, first) => {
                    let lo = u64::from(offset) + u64::from(r[1]) * u64::from(pitch);
                    let hi = u64::from(offset) + u64::from(r[3]) * u64::from(pitch);
                    if let Some(mut l) = live.take_if(|l| overlaps(&l.spans, lo, hi)) {
                        Self::pack_live(&mut l, &mut words, steps, params);
                    }
                    let n = param(
                        params,
                        &[r[0], r[1], r[2], r[3], 0, 0, first, bytes, offset, pitch],
                    );
                    steps.push(Step::Put(n, r));
                }
                Op::Draw(s, start, end, r) => {
                    let mut st = [0u32; STATE_WORDS];
                    st.copy_from_slice(
                        &words[s as usize * STATE_WORDS..(s as usize + 1) * STATE_WORDS],
                    );
                    let buffers = Buffers::of(&st);
                    let key = self.keys[s as usize];
                    if let Some(mut l) = live.take_if(|l| !l.buffers.takes(&buffers)) {
                        Self::pack_live(&mut l, &mut words, steps, params);
                    }
                    // A texture read from what the targets hold: video RAM
                    // gets it first.
                    let tex = Self::texture_spans(&st);
                    if let Some(l) = live.as_mut() {
                        if l.flags != 0
                            && tex.iter().flatten().any(|&(a, b)| overlaps(&l.spans, a, b))
                        {
                            Self::pack_live(l, &mut words, steps, params);
                        }
                    }
                    let l = live.get_or_insert(Live {
                        state: st,
                        buffers,
                        rect: [0; 4],
                        flags: 0,
                        spans: [(0, 0); 2],
                    });
                    let q = l.rect;
                    if empty(q) || !(q[0] <= r[0] && q[1] <= r[1] && r[2] <= q[2] && r[3] <= q[3]) {
                        // The targets take more: what they hold goes back,
                        // then the larger rectangle comes in.
                        Self::pack_live(l, &mut words, steps, params);
                        l.rect = if empty(q) { r } else { union(q, r) };
                        l.spans = l.buffers.spans(l.rect);
                        words.extend_from_slice(&l.state);
                        let ls = (words.len() / STATE_WORDS - 1) as u32;
                        let [x0, y0, x1, y1] = l.rect;
                        let n = param(params, &[x0, y0, x1, y1, ls, 0]);
                        steps.push(Step::Unpack(n, l.rect));
                    }
                    let writes_depth = st[S_DEPTH + 2] != 0 && st[S_DEPTH_WRITE] != 0;
                    l.flags |= 1 | u32::from(writes_depth) << 1;
                    let rect = l.rect;
                    // (A draw step's runs are the last ones in `runs`.)
                    match steps.last_mut() {
                        Some(Step::Draw(_, last_end, sr)) if *sr == rect => match runs.last_mut() {
                            Some(last) if last.2 == key && last.1 == start => last.1 = end,
                            _ => {
                                runs.push((start, end, key));
                                *last_end += 1;
                            }
                        },
                        _ => {
                            runs.push((start, end, key));
                            steps.push(Step::Draw(runs.len() - 1, runs.len(), rect));
                        }
                    }
                }
            }
        }
        self.state_words = words;
        self.live = live;
        self.runs = runs;
        ops.clear();
        self.ops = ops;
    }

    /// Send what is queued once it is large: with the 2D engine on the GPU
    /// too, nothing may bring the GPU's work down for many frames, and the
    /// queue must stay within the buffers a binding may take.
    fn send_if_large(&mut self) {
        const BYTES: usize = 16 << 20;
        if self.records.len() * 4 > BYTES
            || self.put_words.len() * 4 > BYTES
            || self.ops.len() > 1 << 16
        {
            self.send();
        }
    }

    /// Send what is queued.
    fn send(&mut self) {
        if self.ops.is_empty() {
            return;
        }
        let (mut steps, mut params) = (
            std::mem::take(&mut self.steps),
            std::mem::take(&mut self.step_params),
        );
        self.plan(&mut steps, &mut params);
        self.submit(&steps, &params);
        (self.steps, self.step_params) = (steps, params);
        self.records.clear();
        self.put_words.clear();
        self.state_words.clear();
        self.keys.clear();
        self.last_state = None;
    }

    /// Whether bytes `lo..hi` of video RAM are under what the targets
    /// hold.
    fn covers(&self, lo: u64, hi: u64) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| overlaps(&l.spans, lo, hi))
    }

    /// The targets back into video RAM if they are ahead of it (nothing
    /// may be queued).
    fn resolve(&mut self) {
        let Some(mut l) = self.live.take() else {
            return;
        };
        let (mut steps, mut params) = (
            std::mem::take(&mut self.steps),
            std::mem::take(&mut self.step_params),
        );
        steps.clear();
        params.clear();
        let mut words = std::mem::take(&mut self.state_words);
        words.clear();
        Self::pack_live(&mut l, &mut words, &mut steps, &mut params);
        self.live = Some(l);
        self.state_words = words;
        if !steps.is_empty() {
            self.submit(&steps, &params);
        }
        (self.steps, self.step_params) = (steps, params);
        self.state_words.clear();
        self.last_state = None;
    }

    fn submit(&mut self, steps: &[Step], params: &[u32]) {
        if steps.is_empty() {
            return;
        }
        for step in steps {
            if let Step::Draw(first, end, _) = *step {
                for k in first..end {
                    let key = self.runs[k].2;
                    self.ensure_pipeline(key);
                }
            }
        }
        let (device, queue) = (&self.device, &self.queue);
        self.states
            .put(device, queue, bytemuck::cast_slice(&self.state_words));
        self.tris
            .put(device, queue, bytemuck::cast_slice(&self.records));
        self.params.put(device, queue, bytemuck::cast_slice(params));
        let draw_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radeon draw"),
            layout: &self.draw_layout,
            entries: &[
                entry(0, &self.mem),
                entry(1, &self.states.buf),
                entry(2, &self.tris.buf),
            ],
        });
        let pack_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radeon pack"),
            layout: &self.pack_layout,
            entries: &[entry(0, &self.mem), entry(1, &self.states.buf)],
        });
        let params_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radeon params"),
            layout: &self.params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.params.buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(48),
                }),
            }],
        });
        // The scratch buffer, for the largest copy.
        let words = steps
            .iter()
            .filter_map(|s| match s {
                Step::CopyOut(_, r) => Some(u64::from(r[2] - r[0]) * u64::from(r[3] - r[1])),
                _ => None,
            })
            .max();
        let scratch_bind = words.map(|n| {
            let size = (n * 4).max(4).next_power_of_two();
            if self.scratch.as_ref().is_none_or(|b| b.size() < size) {
                self.scratch = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("radeon copy"),
                    size,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                }));
            }
            let buf = self.scratch.as_ref().expect("made above");
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("radeon copy"),
                layout: &self.scratch_layout,
                entries: &[entry(2, buf)],
            })
        });
        let put_bind = steps.iter().any(|s| matches!(s, Step::Put(..))).then(|| {
            self.puts
                .put(device, queue, bytemuck::cast_slice(&self.put_words));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("radeon puts"),
                layout: &self.scratch_layout,
                entries: &[entry(2, &self.puts.buf)],
            })
        });
        let offset = |n: usize| [(n as u64 * PARAM_STRIDE) as u32];
        let groups = |r: [u32; 4]| ((r[2] - r[0]).div_ceil(8), (r[3] - r[1]).div_ceil(8));
        let mut enc = device.create_command_encoder(&Default::default());
        for step in steps {
            match step {
                Step::CopyOut(n, rect) | Step::CopyIn(n, rect) | Step::Put(n, rect) => {
                    let out = matches!(step, Step::CopyOut(..));
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(if out { &self.copy_out } else { &self.copy_in });
                    pass.set_bind_group(0, &pack_bind, &[]);
                    pass.set_bind_group(1, &params_bind, &offset(*n));
                    let from = if matches!(step, Step::Put(..)) {
                        put_bind.as_ref()
                    } else {
                        scratch_bind.as_ref()
                    };
                    pass.set_bind_group(2, from, &[]);
                    let (gx, gy) = groups(*rect);
                    pass.dispatch_workgroups(gx, gy, 1);
                }
                Step::Pack(n, rect) | Step::Fill(n, rect) => {
                    let is_pack = matches!(step, Step::Pack(..));
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(if is_pack { &self.pack } else { &self.fill });
                    pass.set_bind_group(0, &pack_bind, &[]);
                    pass.set_bind_group(1, &params_bind, &offset(*n));
                    if is_pack {
                        pass.set_bind_group(2, &self.targets, &[]);
                        self.counts.2 += 1;
                    }
                    let (gx, gy) = groups(*rect);
                    pass.dispatch_workgroups(gx, gy, 1);
                }
                Step::Unpack(_, rect) | Step::Draw(_, _, rect) => {
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("radeon"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.color_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &self.depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    let [x0, y0, x1, y1] = *rect;
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                    pass.set_bind_group(0, &draw_bind, &[]);
                    match step {
                        Step::Unpack(n, _) => {
                            pass.set_bind_group(1, &params_bind, &offset(*n));
                            pass.set_pipeline(&self.unpack);
                            pass.draw(0..6, 0..1);
                            self.counts.1 += 1;
                        }
                        Step::Draw(first, end, _) => {
                            // (A draw reads no parameters; the layout
                            // wants a block.)
                            pass.set_bind_group(1, &params_bind, &offset(0));
                            for &(start, end, key) in &self.runs[*first..*end] {
                                pass.set_pipeline(&self.pipelines[&key]);
                                pass.draw(start * 3..end * 3, 0..1);
                            }
                            self.counts.0 += 1;
                        }
                        _ => unreachable!(),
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
                label: Some("radeon readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        self.staging.clone().expect("made above")
    }
}

impl Radeon3dGpu for RadeonGpu {
    fn describe(&self) -> String {
        format!("host GPU: {}", self.adapter)
    }

    fn draw(&mut self, state: &State, tris: &[WinTriangle]) {
        let words = encode_state(state);
        let s = self.state_index(&words);
        if self.keys.len() <= s as usize {
            self.keys.resize(s as usize + 1, 0);
        }
        self.keys[s as usize] = pipeline_key(state);
        let start = (self.records.len() / TRI_FLOATS) as u32;
        let mut rect = [u32::MAX, u32::MAX, 0, 0];
        for t in tris {
            self.records.extend_from_slice(&encode_triangle(t, s));
            let b = t.bounds.map(|v| (v.max(0) as u32).min(EXTENT));
            rect = union(rect, b);
        }
        let end = (self.records.len() / TRI_FLOATS) as u32;
        if empty(rect) {
            self.records.truncate(start as usize * TRI_FLOATS);
            return;
        }
        self.ops.push(Op::Draw(s, start, end, rect));
        self.send_if_large();
    }

    fn fill(&mut self, offset: usize, pitch: usize, bytes: usize, rect: [u32; 4], value: u32) {
        if empty(rect) {
            return;
        }
        self.ops.push(Op::Fill(
            offset as u32,
            pitch as u32,
            bytes as u32,
            rect,
            value,
        ));
        self.send_if_large();
    }

    fn copy(
        &mut self,
        src: (usize, usize),
        dst: (usize, usize),
        bytes: usize,
        from: [u32; 2],
        rect: [u32; 4],
    ) {
        if empty(rect) {
            return;
        }
        self.ops.push(Op::Copy(
            [src.0 as u32, src.1 as u32],
            [dst.0 as u32, dst.1 as u32],
            bytes as u32,
            from,
            rect,
        ));
        self.send_if_large();
    }

    fn put(&mut self, offset: usize, pitch: usize, bytes: usize, rect: [u32; 4], pixels: &[u32]) {
        if empty(rect) {
            return;
        }
        let first = self.put_words.len() as u32;
        self.put_words.extend_from_slice(pixels);
        self.ops.push(Op::Put(
            offset as u32,
            pitch as u32,
            bytes as u32,
            rect,
            first,
        ));
        self.send_if_large();
    }

    fn upload(&mut self, addr: usize, bytes: &[u8]) {
        let addr = addr as u64;
        if addr >= self.mem_bytes {
            return;
        }
        let n = (bytes.len() as u64).min(self.mem_bytes - addr) & !3;
        self.send();
        // The host's copy of bytes the targets hold: they go back first,
        // and are behind video RAM afterwards.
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
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("radeon readback"));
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
        self.send();
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    fn counts(&self) -> (u64, u64, u64) {
        self.counts
    }

    fn present(&mut self, words: &[u32], out: &mut Vec<u32>) -> bool {
        let (w, h) = (words[0], words[1]);
        if w == 0 || h == 0 {
            return false;
        }
        // What is queued, and the targets' pixels, into video RAM first.
        self.send();
        self.resolve();
        let size = u64::from(w) * u64::from(h) * 4;
        if self.picture.as_ref().is_none_or(|b| b.size() < size) {
            self.picture = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("radeon picture"),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }));
        }
        let (device, queue) = (&self.device, &self.queue);
        self.present_words
            .put(device, queue, bytemuck::cast_slice(words));
        let picture = self.picture.clone().expect("made above");
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radeon present"),
            layout: &self.present_layout,
            entries: &[
                entry(0, &self.mem),
                entry(1, &picture),
                entry(2, &self.present_words.buf),
            ],
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.present);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        let staging = self.staging(size);
        enc.copy_buffer_to_buffer(&picture, 0, &staging, 0, size);
        self.queue.submit([enc.finish()]);
        let slice = staging.slice(..size);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("radeon picture"));
        let _ = self.device.poll(wgpu::PollType::Wait);
        out.clear();
        out.extend_from_slice(bytemuck::cast_slice(&slice.get_mapped_range()));
        staging.unmap();
        true
    }
}

#[cfg(test)]
mod tests;
