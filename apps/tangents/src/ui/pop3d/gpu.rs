//! The contraption on the GPU, as `ui::object3d` draws its object and with its parts (targets,
//! studio, composite, shadow). The shape moves, so its vertices are written anew for each frame
//! drawn (a hundred kilobytes or a few; frames are drawn only while something moves). The other
//! contraptions' views (`ui::contraption3d`) are drawn with it too: one floats at a time.

use super::scene::Mesh;
use crate::ui::object3d::gpu::{Frame, Shared, Targets, UNIFORM_BYTES, composite, uniform_entry};
use crate::ui::object3d::mesh::STRIDE;
use iced::Rectangle;
use iced::wgpu;
use iced::widget::shader::{self, Viewport};

/// The most vertices and indices a frame may have (more are left off).
pub const MAX_VERTICES: usize = 16_384;
pub const MAX_INDICES: usize = 81_920;

/// What one frame draws: the uniforms and the shape as it stands.
#[derive(Debug, Clone)]
pub struct Draw {
    pub frame: Frame,
    pub vertices: Vec<u8>,
    pub indices: Vec<u8>,
}

impl Draw {
    pub fn new(frame: Frame, mesh: &Mesh) -> Draw {
        let mut vertices = mesh.vertex_bytes();
        let mut indices = mesh.index_bytes();
        // A shape too large is never made (see `scene`); were it, only what fits is drawn.
        if mesh.vertices.len() > MAX_VERTICES || mesh.indices.len() > MAX_INDICES {
            vertices.clear();
            indices.clear();
        }
        Draw { frame, vertices, indices }
    }
}

pub struct Pipeline {
    solid: wgpu::RenderPipeline,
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

/// The widget's bounds in the target, in whole pixels.
fn physical(bounds: &Rectangle, scale: f32, max: u32) -> (i32, i32, u32, u32) {
    let x = (bounds.x * scale).round() as i32;
    let y = (bounds.y * scale).round() as i32;
    let w = ((bounds.width * scale).round() as u32).clamp(1, max);
    let h = ((bounds.height * scale).round() as u32).clamp(1, max);
    (x, y, w, h)
}

impl shader::Pipeline for Pipeline {
    fn trim(&mut self) {
        // Not at the first trim without a draw (see `ui::trim3d`): another window's frame is one.
        if self.used.trimmed() {
            self.targets = None;
        }
    }

    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pop3d"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../object3d/object.wgsl"), include_str!("pop.wgsl")).into()),
        });
        let layout0 =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("pop3d uniforms"), entries: &[uniform_entry()] });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pop3d"),
            bind_group_layouts: &[&layout0],
            push_constant_ranges: &[],
        });
        let shared = Shared { device, module: &module, layout: &layout };
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        let vertex_layout = wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes };
        // Not culled: the parts are closed and the depth test hides their far sides.
        let solid = shared.pipeline("vs_main", "fs_pop", &[vertex_layout], false, Some(true));
        let shadow = shared.pipeline("vs_shadow", "fs_shadow", &[], false, Some(false));
        let (blit_layout, blit) = composite(device, &module, format);
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let vertices = buffer("pop3d vertices", MAX_VERTICES as u64 * STRIDE, wgpu::BufferUsages::VERTEX);
        let indices = buffer("pop3d indices", MAX_INDICES as u64 * 4, wgpu::BufferUsages::INDEX);
        let uniforms = buffer("pop3d uniforms", UNIFORM_BYTES, wgpu::BufferUsages::UNIFORM);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pop3d uniforms"),
            layout: &layout0,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        Pipeline {
            solid,
            shadow,
            blit,
            vertices,
            indices,
            index_count: 0,
            uniforms,
            group,
            blit_layout,
            srgb: format.is_srgb(),
            targets: None,
            used: crate::ui::trim3d::Use::new(),
        }
    }
}

impl shader::Primitive for Draw {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let max = device.limits().max_texture_dimension_2d.min(8192);
        let (x, y, w, h) = physical(bounds, viewport.scale_factor(), max);
        if pipeline.targets.as_ref().is_none_or(|t| t.size != (w, h)) {
            pipeline.targets = Some(Targets::new(device, &pipeline.blit_layout, &pipeline.uniforms, (w, h)));
        }
        pipeline.used.drawn();
        queue.write_buffer(&pipeline.uniforms, 0, &self.frame.bytes(pipeline.srgb, [x as f32, y as f32]));
        queue.write_buffer(&pipeline.vertices, 0, &self.vertices);
        queue.write_buffer(&pipeline.indices, 0, &self.indices);
        pipeline.index_count = (self.indices.len() / 4) as u32;
    }

    fn render(&self, pipeline: &Pipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let Some(t) = &pipeline.targets else { return };
        {
            let mut pass = t.pass(encoder);
            pass.set_bind_group(0, &pipeline.group, &[]);
            pass.set_pipeline(&pipeline.shadow);
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&pipeline.solid);
            pass.set_vertex_buffer(0, pipeline.vertices.slice(..));
            pass.set_index_buffer(pipeline.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..pipeline.index_count, 0, 0..1);
        }
        t.composite(&pipeline.blit, encoder, target, clip);
    }
}
