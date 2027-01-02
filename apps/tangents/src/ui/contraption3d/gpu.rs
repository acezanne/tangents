//! Contraptions on the GPU: into targets of their own (`object3d`'s: multisampled, with a depth
//! buffer), then over the app. The aura first, the shadow on the floor, then the parts; the
//! surfaces are `contraption.wgsl`'s.
//!
//! Several may be seen in one frame (one floating, the small pictures in the panel): what a view
//! needs of its own (its targets, its buffers) is kept under its key, and let go of a little
//! after it was last drawn. What is the same as in the frame before is not sent again, and a view
//! none of which changed is not drawn again (the app may draw its frames for something else): its
//! last picture is put over the app.

use super::mesh::{Mesh, STRIDE};
use super::waves::LEVELS;
use crate::ui::object3d::gpu::{Frame, Shared, Targets, UNIFORM_BYTES, composite, uniform_entry};
use crate::ui::trim3d::Use;
use iced::wgpu;
use iced::widget::shader::{self, Viewport};
use iced::{Rectangle, Size};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// The most vertices and indices a frame may have (a shape with more is not drawn; none has).
pub const MAX_VERTICES: usize = 65_536;
pub const MAX_INDICES: usize = 393_216;
/// As the shader has them.
pub const SHEETS: usize = 3;
pub const SOLIDS: usize = 16;
pub const WAVE_FLOATS: usize = 8 + LEVELS;
const SCENE_FLOATS: usize = 4 * (6 + 2 * SHEETS + 2 * SOLIDS) + WAVE_FLOATS;

/// The app round the contraption dimmed: how much (0 … 1), round what (the contraption, and its
/// controls: `bar`, empty while there are none; the two in one shape), and where it may be
/// (points, within the view), and the colour it fades to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aura {
    pub amount: f32,
    pub about: Rectangle,
    pub bar: Rectangle,
    pub room: Rectangle,
    pub back: [f32; 3],
}

impl Default for Aura {
    fn default() -> Self {
        let none = Rectangle::with_size(Size::ZERO);
        Aura { amount: 0.0, about: none, bar: none, room: none, back: [0.0; 3] }
    }
}

/// What the surfaces are lit by and mirror, beside the studio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    /// Sheets: the middle of the top; half the length and the width, the thickness, and how high it is arched
    /// (0: flat; any: round, its middle then the rim's); the surface.
    pub sheets: Vec<([f32; 3], [f32; 4], f32)>,
    /// What is placed on them: from here to there, so thick, of this surface.
    pub solids: Vec<([f32; 3], [f32; 3], f32, f32)>,
    /// The floor's height, and how dark the shadow on it is.
    pub ground: [f32; 2],
    pub aura: Aura,
    /// The rings running out from the transducer (see `Waves::floats`; none: all 0).
    pub waves: [f32; WAVE_FLOATS],
}

impl Scene {
    fn bytes(&self, scale: f32) -> Vec<u8> {
        let mut f: Vec<f32> = Vec::with_capacity(SCENE_FLOATS);
        let (sheets, solids) = (self.sheets.len().min(SHEETS), self.solids.len().min(SOLIDS));
        let a = &self.aura;
        let arch = self.sheets.iter().map(|s| s.1[3]).fold(0.0, f32::max);
        f.extend([sheets as f32, solids as f32, a.amount, scale]);
        for r in [a.about, a.bar] {
            f.extend([r.center_x(), r.center_y(), 0.5 * r.width, 0.5 * r.height].map(|v| v * scale));
        }
        f.extend([a.room.x, a.room.y, a.room.x + a.room.width, a.room.y + a.room.height].map(|v| v * scale));
        f.extend([a.back[0], a.back[1], a.back[2], arch, self.ground[0], self.ground[1], 0.0, 0.0]);
        for (at, half, part) in &self.sheets[..sheets] {
            f.extend([at[0], at[1], at[2], *part, half[0], half[1], half[2], half[3]]);
        }
        f.resize(4 * (6 + 2 * SHEETS), 0.0);
        for (a, b, r, part) in &self.solids[..solids] {
            f.extend([a[0], a[1], a[2], *r, b[0], b[1], b[2], *part]);
        }
        f.resize(SCENE_FLOATS - WAVE_FLOATS, 0.0);
        f.extend(self.waves);
        f.into_iter().flat_map(f32::to_le_bytes).collect()
    }
}

/// What one frame draws, for the view `key`.
#[derive(Debug, Clone)]
pub struct Draw {
    key: u64,
    frame: Frame,
    scene: Scene,
    vertices: Vec<u8>,
    indices: Vec<u8>,
}

impl Draw {
    pub fn new(key: u64, frame: Frame, scene: Scene, mesh: &Mesh) -> Draw {
        let fits = mesh.vertices.len() <= MAX_VERTICES && mesh.indices.len() <= MAX_INDICES;
        let (vertices, indices) = if fits { (mesh.vertex_bytes(), mesh.index_bytes()) } else { Default::default() };
        Draw { key, frame, scene, vertices, indices }
    }
}

/// What one view has of its own.
struct Own {
    uniforms: wgpu::Buffer,
    scene: wgpu::Buffer,
    group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    targets: Targets,
    used: Use,
    /// What was sent last: the uniforms, the scene, the vertices, the indices.
    sent: [Vec<u8>; 4],
    /// The picture is not of what was sent last.
    stale: AtomicBool,
}

pub struct Pipeline {
    parts: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    aura: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    blit_layout: wgpu::BindGroupLayout,
    srgb: bool,
    own: HashMap<u64, Own>,
}

fn buffer(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

impl Pipeline {
    fn own(&self, device: &wgpu::Device, size: (u32, u32), vertices: u64, indices: u64) -> Own {
        let uniforms = buffer(device, "contraption uniforms", UNIFORM_BYTES, wgpu::BufferUsages::UNIFORM);
        let scene = buffer(device, "contraption scene", 4 * SCENE_FLOATS as u64, wgpu::BufferUsages::UNIFORM);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("contraption"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: scene.as_entire_binding() },
            ],
        });
        Own {
            vertices: buffer(device, "contraption vertices", vertices, wgpu::BufferUsages::VERTEX),
            indices: buffer(device, "contraption indices", indices, wgpu::BufferUsages::INDEX),
            index_count: 0,
            targets: Targets::new(device, &self.blit_layout, &uniforms, size),
            uniforms,
            scene,
            group,
            used: Use::new(),
            sent: Default::default(),
            stale: AtomicBool::new(true),
        }
    }
}

impl shader::Pipeline for Pipeline {
    fn trim(&mut self) {
        self.own.retain(|_, o| !o.used.trimmed());
    }

    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("contraption"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../object3d/object.wgsl"), include_str!("contraption.wgsl")).into()),
        });
        let entries = [uniform_entry(), wgpu::BindGroupLayoutEntry { binding: 2, ..uniform_entry() }];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("contraption"), entries: &entries });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("contraption"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shared = Shared { device, module: &module, layout: &all };
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2, 4 => Float32];
        let vertex = wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes };
        // Not culled: the parts are closed and the depth test hides their far sides.
        let parts = shared.pipeline("vs_part", "fs_part", &[vertex], false, Some(true));
        let ground = shared.pipeline("vs_ground", "fs_ground", &[], false, Some(false));
        let aura = shared.pipeline("vs_aura", "fs_aura", &[], false, Some(false));
        let (blit_layout, blit) = composite(device, &module, format);
        Pipeline { parts, ground, aura, blit, layout, blit_layout, srgb: format.is_srgb(), own: HashMap::new() }
    }
}

impl shader::Primitive for Draw {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let (scale, max) = (viewport.scale_factor(), device.limits().max_texture_dimension_2d.min(8192));
        let pixels = |v: f32| ((v * scale).round() as u32).clamp(1, max);
        let size = (pixels(bounds.width), pixels(bounds.height));
        let (vertices, indices) = (self.vertices.len() as u64, self.indices.len() as u64);
        let fits = |o: &Own| o.targets.size == size && o.vertices.size() >= vertices && o.indices.size() >= indices;
        if !pipeline.own.get(&self.key).is_some_and(fits) {
            // (Room to grow: a part more is no reason to make everything again.)
            let own = pipeline.own(device, size, vertices.max(1 << 16).next_power_of_two(), indices.max(1 << 16).next_power_of_two());
            pipeline.own.insert(self.key, own);
        }
        let srgb = pipeline.srgb;
        let Some(own) = pipeline.own.get_mut(&self.key) else { return };
        own.used.drawn();
        let uniforms = self.frame.bytes(srgb, [(bounds.x * scale).round(), (bounds.y * scale).round()]);
        let scene = self.scene.bytes(scale);
        let buffers = [&own.uniforms, &own.scene, &own.vertices, &own.indices];
        for ((now, buffer), sent) in [&uniforms, &scene, &self.vertices, &self.indices].into_iter().zip(buffers).zip(&mut own.sent) {
            if now != sent {
                queue.write_buffer(buffer, 0, now);
                sent.clone_from(now);
                own.stale.store(true, Ordering::Relaxed);
            }
        }
        own.index_count = (indices / 4) as u32;
    }

    fn render(&self, pipeline: &Pipeline, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: &Rectangle<u32>) {
        let Some(own) = pipeline.own.get(&self.key) else { return };
        if own.stale.swap(false, Ordering::Relaxed) {
            let mut pass = own.targets.pass(encoder);
            pass.set_bind_group(0, &own.group, &[]);
            if self.scene.aura.amount > 0.0 {
                pass.set_pipeline(&pipeline.aura);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(&pipeline.ground);
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&pipeline.parts);
            pass.set_vertex_buffer(0, own.vertices.slice(..));
            pass.set_index_buffer(own.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..own.index_count, 0, 0..1);
        }
        own.targets.composite(&pipeline.blit, encoder, target, clip);
    }
}
