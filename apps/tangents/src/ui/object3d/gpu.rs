//! The object on the GPU, through iced's `shader` widget (on the wgpu device iced already
//! made). iced draws a custom primitive into its own frame with no depth buffer and no
//! multisampling, so the object is drawn into targets of its own the size of the widget (4×
//! multisampled colour, depth), resolved, and composited over the frame with premultiplied
//! alpha: the app shows through wherever the object is not.
//!
//! Per frame: `prepare` writes one uniform block (and makes the targets again when the widget's
//! size in pixels changed); `render` records two passes (the object and its shadow; the
//! composite). The mesh is uploaded once, when iced first makes the pipeline.
//!
//! One object at a time: the targets and uniforms are the pipeline's (iced keeps one pipeline
//! per primitive type), so two of these widgets in one frame would share them.

use super::mesh::{self, Mesh, STRIDE};
use iced::Rectangle;
use iced::wgpu;
use iced::wgpu::util::DeviceExt;
use iced::widget::shader::{self, Viewport};

/// The offscreen targets' formats and sample count (4× is supported for these formats on every
/// wgpu backend that meets WebGPU's baseline).
pub const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SAMPLES: u32 = 4;
/// The uniform block's size, bytes (two matrices, six vectors).
pub const UNIFORM_BYTES: u64 = 64 * 2 + 16 * 6;

/// What one frame draws: everything the shader reads, ready to write.
#[derive(Debug, Clone)]
pub struct Frame {
    pub view_proj: [f32; 16],
    pub model: [f32; 16],
    pub eye: [f32; 3],
    /// Linear RGB.
    pub body: [f32; 3],
    pub inlay: [f32; 3],
    pub material: f32,
    pub dark: bool,
    /// The contact shadow: centre (x, z), ground height, strength, radii (x, z).
    pub shadow: [f32; 6],
}

impl Frame {
    pub fn bytes(&self, srgb: bool, origin: [f32; 2]) -> Vec<u8> {
        let s = &self.shadow;
        let floats: Vec<f32> = self
            .view_proj
            .iter()
            .chain(self.model.iter())
            .copied()
            .chain([self.eye[0], self.eye[1], self.eye[2], 1.0])
            .chain([self.body[0], self.body[1], self.body[2], 1.0])
            .chain([self.inlay[0], self.inlay[1], self.inlay[2], 1.0])
            .chain([self.material, if self.dark { 1.0 } else { 0.0 }, if srgb { 1.0 } else { 0.0 }, 0.0])
            .chain([s[0], s[2], s[1], s[3]])
            .chain([s[4], s[5], origin[0], origin[1]])
            .collect();
        floats.into_iter().flat_map(f32::to_le_bytes).collect()
    }
}

/// The primitive iced hands to the pipeline each frame.
#[derive(Debug, Clone)]
pub struct Draw(pub Frame);

/// The widget's bounds in the target, in whole pixels.
fn physical(bounds: &Rectangle, scale: f32, max: u32) -> (i32, i32, u32, u32) {
    let x = (bounds.x * scale).round() as i32;
    let y = (bounds.y * scale).round() as i32;
    let w = ((bounds.width * scale).round() as u32).clamp(1, max);
    let h = ((bounds.height * scale).round() as u32).clamp(1, max);
    (x, y, w, h)
}

/// What the object is drawn into, and the composite's bindings (`ui::bug3d`'s too).
pub struct Targets {
    pub size: (u32, u32),
    pub msaa: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub resolve: wgpu::TextureView,
    pub blit_group: wgpu::BindGroup,
}

pub struct Pipeline {
    object: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
    blit_layout: wgpu::BindGroupLayout,
    srgb: bool,
    targets: Option<Targets>,
    /// Whether it was drawn of late: when the targets are let go of (see `ui::trim3d`).
    used: crate::ui::trim3d::Use,
}

fn premultiplied(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })
}

pub fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

pub struct Shared<'a> {
    pub device: &'a wgpu::Device,
    pub module: &'a wgpu::ShaderModule,
    pub layout: &'a wgpu::PipelineLayout,
}

impl Shared<'_> {
    pub fn pipeline(&self, vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout<'_>], cull: bool, depth: Option<bool>) -> wgpu::RenderPipeline {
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
            depth_stencil: depth.map(|write| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: write,
                depth_compare: if write { wgpu::CompareFunction::Less } else { wgpu::CompareFunction::Always },
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: self.module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[premultiplied(COLOR)],
            }),
            multiview: None,
            cache: None,
        })
    }
}

/// The composite over the frame (`vs_blit`, `fs_blit` in `module`): its bindings' layout and pipeline.
pub fn composite(device: &wgpu::Device, module: &wgpu::ShaderModule, format: wgpu::TextureFormat) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
    let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("object3d composite"),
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
    let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("object3d composite"),
        bind_group_layouts: &[&blit_layout],
        push_constant_ranges: &[],
    });
    let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("object3d composite"),
        layout: Some(&blit_pipeline_layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_blit"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_blit"),
            compilation_options: Default::default(),
            targets: &[premultiplied(format)],
        }),
        multiview: None,
        cache: None,
    });
    (blit_layout, blit)
}

impl Targets {
    pub fn new(device: &wgpu::Device, blit_layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer, size: (u32, u32)) -> Targets {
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
        let msaa = texture("object3d msaa", COLOR, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = texture("object3d depth", DEPTH, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve = texture("object3d resolve", COLOR, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let blit_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("object3d composite"),
            layout: blit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&resolve) },
            ],
        });
        Targets { size, msaa, depth, resolve, blit_group }
    }

    /// The pass the object is drawn in.
    pub fn pass<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("object3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.msaa,
                depth_slice: None,
                resolve_target: Some(&self.resolve),
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        })
    }

    /// The picture over the frame.
    pub fn composite(&self, blit: &wgpu::RenderPipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("object3d composite"),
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
        pass.set_pipeline(blit);
        pass.set_bind_group(0, &self.blit_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl shader::Pipeline for Pipeline {
    /// After each frame: a frame that did not draw the object frees its targets (tens of
    /// megabytes at scale 2), so a put-away object costs no GPU memory but its mesh.
    fn trim(&mut self) {
        // Not at the first trim without a draw (see `ui::trim3d`): another window's frame is one.
        if self.used.trimmed() {
            self.targets = None;
        }
    }

    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("object3d"),
            source: wgpu::ShaderSource::Wgsl(include_str!("object.wgsl").into()),
        });
        let layout0 =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("object3d uniforms"), entries: &[uniform_entry()] });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("object3d"),
            bind_group_layouts: &[&layout0],
            push_constant_ranges: &[],
        });
        let shared = Shared { device, module: &module, layout: &layout };
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        let vertex_layout = wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes };
        let object = shared.pipeline("vs_main", "fs_main", &[vertex_layout], true, Some(true));
        let shadow = shared.pipeline("vs_shadow", "fs_shadow", &[], false, Some(false));
        let (blit_layout, blit) = composite(device, &module, format);
        let mesh: Mesh = mesh::ribbon();
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("object3d vertices"),
            contents: &mesh.vertex_bytes(),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("object3d indices"),
            contents: &mesh.index_bytes(),
            usage: wgpu::BufferUsages::INDEX,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("object3d uniforms"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("object3d uniforms"),
            layout: &layout0,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        Pipeline {
            object,
            shadow,
            blit,
            vertices,
            indices,
            index_count: mesh.indices.len() as u32,
            uniforms,
            group,
            blit_layout,
            srgb: format.is_srgb(),
            targets: None,
            used: crate::ui::trim3d::Use::new(),
        }
    }
}

impl Pipeline {
    fn targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        self.targets = Some(Targets::new(device, &self.blit_layout, &self.uniforms, size));
    }
}

impl shader::Primitive for Draw {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let max = device.limits().max_texture_dimension_2d.min(8192);
        let (x, y, w, h) = physical(bounds, viewport.scale_factor(), max);
        pipeline.targets(device, (w, h));
        pipeline.used.drawn();
        queue.write_buffer(&pipeline.uniforms, 0, &self.0.bytes(pipeline.srgb, [x as f32, y as f32]));
    }

    fn render(&self, pipeline: &Pipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let Some(t) = &pipeline.targets else { return };
        {
            let mut pass = t.pass(encoder);
            pass.set_bind_group(0, &pipeline.group, &[]);
            pass.set_pipeline(&pipeline.shadow);
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&pipeline.object);
            pass.set_vertex_buffer(0, pipeline.vertices.slice(..));
            pass.set_index_buffer(pipeline.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..pipeline.index_count, 0, 0..1);
        }
        t.composite(&pipeline.blit, encoder, target, clip);
    }
}
