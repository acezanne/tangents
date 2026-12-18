//! The piano room on the GPU, as `ui::object3d` draws its object: through iced's `shader`
//! widget on the device iced already made, into targets of its own the widget's size (4×
//! multisampled colour, depth), resolved, then composited over the frame through the security
//! camera's lens. Three passes into the targets in one render pass (the lit solids, which write
//! depth; the glowing lines and the flames, which only test it), then the composite.
//!
//! Hidden candles leave out the candlesticks (the solids' last indices) and the flames' pass;
//! their light is in the uniforms all the same.
//!
//! Per frame: `prepare` writes one uniform block (and makes the targets again when the widget's
//! size in pixels changed). The geometry is uploaded once, when iced first makes the pipeline;
//! a frame without the room lets its targets go (see `trim`).

use super::scene::{self, SEG_BYTES, VERTEX_BYTES};
use iced::Rectangle;
use iced::wgpu;
use iced::wgpu::util::DeviceExt;
use iced::widget::shader::{self, Viewport};

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
/// The uniform block: a matrix, twelve vectors, the 23 vectors of the keys' dips.
const UNIFORM_BYTES: u64 = 64 + 16 * 12 + 16 * 23;

/// What one frame draws.
#[derive(Debug, Clone)]
pub struct Frame {
    pub view_proj: [f32; 16],
    pub eye: [f32; 3],
    pub time: f32,
    /// Linear RGB.
    pub ink: [f32; 3],
    pub bg: [f32; 3],
    /// A dark room (the background is dark: a dim ambient, a deeper vignette).
    pub dark: bool,
    /// The lines glow (lighter than the background: added light) or are drawn as ink over it.
    pub glow: bool,
    /// The candles and their flames drawn (their light is there either way).
    pub candles: bool,
    /// The floor's fade: the old walls' half width and half depth, the room's middle (z), and
    /// the fade's length; and where it begins (see `scene::floor_fade_of`).
    pub floor: [f32; 4],
    pub extent: f32,
    /// The wicks' tips and each one's light now.
    pub flames: [([f32; 3], f32); 2],
    /// The candles' light colour (linear) and the flames' height.
    pub flame_col: [f32; 3],
    pub flame_h: f32,
    pub barrel: f32,
    pub lens: f32,
    pub warmth: f32,
    pub brightness: f32,
    pub grain: bool,
    /// The piano shown; the `real` model's wood (linear) and gloss (0 … 1).
    pub model: scene::Model,
    pub wood: [f32; 3],
    pub gloss: f32,
    /// 88 keys, then the three pedals, each 0 (up) … 1 (down).
    pub dips: [f32; 92],
}

impl Frame {
    pub fn bytes(&self, srgb: bool, size: (u32, u32), scale: f32, origin: [f32; 2]) -> Vec<u8> {
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        let f = &self.flames;
        let floats: Vec<f32> = self
            .view_proj
            .iter()
            .copied()
            .chain([self.eye[0], self.eye[1], self.eye[2], self.time])
            .chain([self.ink[0], self.ink[1], self.ink[2], b(self.dark)])
            .chain([self.bg[0], self.bg[1], self.bg[2], b(srgb)])
            .chain([f[0].0[0], f[0].0[1], f[0].0[2], f[0].1])
            .chain([f[1].0[0], f[1].0[1], f[1].0[2], f[1].1])
            .chain([self.flame_col[0], self.flame_col[1], self.flame_col[2], self.flame_h])
            .chain([size.0 as f32, size.1 as f32, self.barrel, self.lens])
            .chain([self.warmth, self.brightness, scale, origin[0]])
            .chain([origin[1], b(self.grain), 0.0, 0.0])
            .chain([b(self.glow), b(self.candles), self.extent, self.model.index()])
            .chain(self.floor)
            .chain([self.wood[0], self.wood[1], self.wood[2], self.gloss])
            .chain(self.dips.iter().copied())
            .collect();
        floats.into_iter().flat_map(f32::to_le_bytes).collect()
    }
}

#[derive(Debug, Clone)]
pub struct Draw(pub Frame);

fn physical(bounds: &Rectangle, scale: f32, max: u32) -> (i32, i32, u32, u32) {
    let x = (bounds.x * scale).round() as i32;
    let y = (bounds.y * scale).round() as i32;
    let w = ((bounds.width * scale).round() as u32).clamp(1, max);
    let h = ((bounds.height * scale).round() as u32).clamp(1, max);
    (x, y, w, h)
}

struct Targets {
    size: (u32, u32),
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    blit_group: wgpu::BindGroup,
}

pub struct Pipeline {
    solids: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    flames: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    segs: wgpu::Buffer,
    /// Which runs of the buffers each model draws (see `scene::Built`).
    built: scene::Built,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
    blit_layout: wgpu::BindGroupLayout,
    srgb: bool,
    targets: Option<(Targets, wgpu::TextureView)>,
    used: bool,
}

fn premultiplied(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })
}

fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

struct Shared<'a> {
    device: &'a wgpu::Device,
    module: &'a wgpu::ShaderModule,
    layout: &'a wgpu::PipelineLayout,
}

/// How a pass meets the depth buffer.
#[derive(Clone, Copy)]
enum Depth {
    Write,
    Test,
}

impl Shared<'_> {
    fn pipeline(&self, vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout<'_>], cull: bool, depth: Depth) -> wgpu::RenderPipeline {
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(vs),
            layout: Some(self.layout),
            vertex: wgpu::VertexState { module: self.module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: cull.then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: matches!(depth, Depth::Write),
                depth_compare: match depth {
                    Depth::Write => wgpu::CompareFunction::Less,
                    Depth::Test => wgpu::CompareFunction::LessEqual,
                },
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState { module: self.module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[premultiplied(COLOR)] }),
            multiview: None,
            cache: None,
        })
    }
}

impl shader::Pipeline for Pipeline {
    fn trim(&mut self) {
        if !self.used {
            self.targets = None;
        }
        self.used = false;
    }

    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("room3d"), source: wgpu::ShaderSource::Wgsl(include_str!("room.wgsl").into()) });
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("room3d uniforms"), entries: &[uniform_entry()] });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("room3d composite"),
            entries: &[
                uniform_entry(),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("room3d"), bind_group_layouts: &[&layout0], push_constant_ranges: &[] });
        let shared = Shared { device, module: &module, layout: &layout };
        let solid_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Float32];
        let solid_layout = wgpu::VertexBufferLayout { array_stride: VERTEX_BYTES, step_mode: wgpu::VertexStepMode::Vertex, attributes: &solid_attrs };
        let seg_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32];
        let seg_layout = wgpu::VertexBufferLayout { array_stride: SEG_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &seg_attrs };
        let solids = shared.pipeline("vs_solid", "fs_solid", &[solid_layout], false, Depth::Write);
        let lines = shared.pipeline("vs_line", "fs_line", &[seg_layout], false, Depth::Test);
        let flames = shared.pipeline("vs_flame", "fs_flame", &[], false, Depth::Test);
        let blit_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("room3d composite"), bind_group_layouts: &[&blit_layout], push_constant_ranges: &[] });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("room3d composite"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_blit"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_blit"), compilation_options: Default::default(), targets: &[premultiplied(format)] }),
            multiview: None,
            cache: None,
        });
        let mut built = scene::build();
        let mesh = &built.solids;
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("room3d vertices"), contents: &mesh.vertex_bytes(), usage: wgpu::BufferUsages::VERTEX });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("room3d indices"), contents: &mesh.index_bytes(), usage: wgpu::BufferUsages::INDEX });
        let seg_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("room3d lines"), contents: &scene::seg_bytes(&built.segs), usage: wgpu::BufferUsages::VERTEX });
        // On the GPU now: only the ranges are kept.
        built.solids = scene::Solids::default();
        built.segs = Vec::new();
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("room3d uniforms"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("room3d uniforms"),
            layout: &layout0,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        Pipeline {
            solids,
            lines,
            flames,
            blit,
            vertices,
            indices,
            segs: seg_buf,
            built,
            uniforms,
            group,
            blit_layout,
            srgb: format.is_srgb(),
            targets: None,
            used: false,
        }
    }
}

impl Pipeline {
    fn targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.0.size == size) {
            return;
        }
        let texture = |label: &str, format: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let msaa = texture("room3d msaa", COLOR, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = texture("room3d depth", DEPTH, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve = texture("room3d resolve", COLOR, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("room3d composite"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&resolve) },
            ],
        });
        self.targets = Some((Targets { size, msaa, depth, blit_group }, resolve));
    }
}

impl shader::Primitive for Draw {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let max = device.limits().max_texture_dimension_2d.min(8192);
        let scale = viewport.scale_factor();
        let (x, y, w, h) = physical(bounds, scale, max);
        pipeline.targets(device, (w, h));
        pipeline.used = true;
        queue.write_buffer(&pipeline.uniforms, 0, &self.0.bytes(pipeline.srgb, (w, h), scale, [x as f32, y as f32]));
    }

    fn render(&self, pipeline: &Pipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let Some((t, resolve)) = &pipeline.targets else { return };
        let bg = self.0.bg;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("room3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: srgb(bg[0]), g: srgb(bg[1]), b: srgb(bg[2]), a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &pipeline.group, &[]);
            pass.set_pipeline(&pipeline.solids);
            pass.set_vertex_buffer(0, pipeline.vertices.slice(..));
            pass.set_index_buffer(pipeline.indices.slice(..), wgpu::IndexFormat::Uint32);
            let b = &pipeline.built;
            for r in b.solid_ranges(self.0.model) {
                pass.draw_indexed(r, 0, 0..1);
            }
            if self.0.candles {
                pass.draw_indexed(b.candles.clone(), 0, 0..1);
            }
            pass.set_pipeline(&pipeline.lines);
            pass.set_vertex_buffer(0, pipeline.segs.slice(..));
            for r in b.line_ranges(self.0.model) {
                if !r.is_empty() {
                    pass.draw(0..6, r);
                }
            }
            if self.0.candles {
                pass.set_pipeline(&pipeline.flames);
                pass.draw(0..6, 0..4);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("room3d composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_scissor_rect(clip.x, clip.y, clip.width, clip.height);
        pass.set_pipeline(&pipeline.blit);
        pass.set_bind_group(0, &t.blit_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// A linear channel as the target's (sRGB-encoded) value.
fn srgb(c: f32) -> f64 {
    let c = c.clamp(0.0, 1.0);
    f64::from(if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 })
}
