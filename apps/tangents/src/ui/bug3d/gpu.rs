//! The bug on the GPU, as `ui::object3d` draws its object and with its parts (targets, studio,
//! composite). Its widget is the whole window, so that nothing cuts it off; its targets are only
//! as large as the bug shows: the view is cropped to a square about it, in steps of [`STEP`]
//! pixels, so a dance never makes them anew.

use super::model::{self, BONES, STRIDE};
use crate::ui::object3d::camera::mul;
use crate::ui::object3d::gpu::{Frame, Shared, Targets, UNIFORM_BYTES, composite, uniform_entry};
use iced::wgpu;
use iced::wgpu::util::DeviceExt;
use iced::widget::shader::{self, Viewport};
use iced::{Point, Rectangle, Size};

const STEP: u32 = 64;
const BONE_BYTES: u64 = 64 * BONES as u64;

/// What one frame draws: the uniforms, the parts' matrices, where in the widget the bug is
/// (points).
#[derive(Debug, Clone)]
pub struct Draw {
    pub frame: Frame,
    pub bones: [[f32; 16]; BONES],
    pub shows: Rectangle,
}

pub struct Pipeline {
    bug: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    uniforms: wgpu::Buffer,
    bones: wgpu::Buffer,
    group: wgpu::BindGroup,
    blit_layout: wgpu::BindGroupLayout,
    srgb: bool,
    targets: Option<Targets>,
    /// Where the picture goes, in the target's pixels.
    at: Rectangle<u32>,
    /// Whether it was drawn of late: when the targets are let go of (see `ui::trim3d`).
    used: crate::ui::trim3d::Use,
}

/// The pixels the picture takes, from the widget's corner: `shows` within a widget of `size`
/// pixels, its size a multiple of [`STEP`]. None: nothing of it shows.
pub fn picture(shows: Rectangle, scale: f32, size: Size<u32>) -> Option<Rectangle<u32>> {
    let whole = Rectangle::with_size(Size::new(size.width as f32, size.height as f32));
    let r = (shows * scale).intersection(&whole)?;
    let (x, y) = (r.x.floor() as u32, r.y.floor() as u32);
    let step = |v: f32| (v.ceil() as u32).max(1).next_multiple_of(STEP);
    Some(Rectangle { x, y, width: step(r.x + r.width - x as f32), height: step(r.y + r.height - y as f32) })
}

/// `view_proj` for the pixels `at` of a widget of `size` pixels alone.
pub fn cropped(view_proj: &[f32; 16], at: Rectangle<u32>, size: Size<u32>) -> [f32; 16] {
    let (w, h) = (size.width as f32, size.height as f32);
    let (sx, sy) = (w / at.width as f32, h / at.height as f32);
    let cx = 2.0 * (at.x as f32 + 0.5 * at.width as f32) / w - 1.0;
    let cy = 1.0 - 2.0 * (at.y as f32 + 0.5 * at.height as f32) / h;
    let mut m = crate::ui::object3d::camera::identity();
    m[0] = sx;
    m[5] = sy;
    m[12] = -cx * sx;
    m[13] = -cy * sy;
    mul(&m, view_proj)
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
            label: Some("bug3d"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../object3d/object.wgsl"), include_str!("bug.wgsl")).into()),
        });
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bug3d uniforms"),
            entries: &[uniform_entry(), wgpu::BindGroupLayoutEntry { binding: 2, ..uniform_entry() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bug3d"),
            bind_group_layouts: &[&layout0],
            push_constant_ranges: &[],
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2];
        let vertex_layout = wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes };
        let bug = Shared { device, module: &module, layout: &layout }.pipeline("vs_bug", "fs_bug", &[vertex_layout], true, Some(true));
        let (blit_layout, blit) = composite(device, &module, format);
        let mesh = model::mesh();
        let buffer = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let block = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (uniforms, bones) = (block("bug3d uniforms", UNIFORM_BYTES), block("bug3d parts", BONE_BYTES));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bug3d uniforms"),
            layout: &layout0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: bones.as_entire_binding() },
            ],
        });
        Pipeline {
            bug,
            blit,
            vertices: buffer("bug3d vertices", &mesh.vertex_bytes(), wgpu::BufferUsages::VERTEX),
            indices: buffer("bug3d indices", &mesh.index_bytes(), wgpu::BufferUsages::INDEX),
            index_count: mesh.indices.len() as u32,
            uniforms,
            bones,
            group,
            blit_layout,
            srgb: format.is_srgb(),
            targets: None,
            at: Rectangle { x: 0, y: 0, width: 0, height: 0 },
            used: crate::ui::trim3d::Use::new(),
        }
    }
}

impl shader::Primitive for Draw {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let scale = viewport.scale_factor();
        let px = |v: f32| (v * scale).round().max(1.0) as u32;
        let size = Size::new(px(bounds.width), px(bounds.height));
        let Some(at) = picture(self.shows, scale, size) else {
            pipeline.targets = None;
            return;
        };
        if pipeline.targets.as_ref().is_none_or(|t| t.size != (at.width, at.height)) {
            pipeline.targets = Some(Targets::new(device, &pipeline.blit_layout, &pipeline.uniforms, (at.width, at.height)));
        }
        pipeline.used.drawn();
        let corner = Point::new((bounds.x * scale).round().max(0.0) as u32, (bounds.y * scale).round().max(0.0) as u32);
        pipeline.at = Rectangle { x: at.x + corner.x, y: at.y + corner.y, ..at };
        let frame = Frame { view_proj: cropped(&self.frame.view_proj, at, size), ..self.frame.clone() };
        queue.write_buffer(&pipeline.uniforms, 0, &frame.bytes(pipeline.srgb, [pipeline.at.x as f32, pipeline.at.y as f32]));
        let bones: Vec<u8> = self.bones.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&pipeline.bones, 0, &bones);
    }

    fn render(&self, pipeline: &Pipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let Some(t) = &pipeline.targets else { return };
        // Only where the picture is, within what may be drawn on.
        let at = pipeline.at;
        let (x, y) = (at.x.max(clip.x), at.y.max(clip.y));
        let (right, bottom) = ((at.x + at.width).min(clip.x + clip.width), (at.y + at.height).min(clip.y + clip.height));
        if right <= x || bottom <= y {
            return;
        }
        {
            let mut pass = t.pass(encoder);
            pass.set_bind_group(0, &pipeline.group, &[]);
            pass.set_pipeline(&pipeline.bug);
            pass.set_vertex_buffer(0, pipeline.vertices.slice(..));
            pass.set_index_buffer(pipeline.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..pipeline.index_count, 0, 0..1);
        }
        t.composite(&pipeline.blit, encoder, target, &Rectangle { x, y, width: right - x, height: bottom - y });
    }
}
