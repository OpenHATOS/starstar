use std::{mem::size_of, sync::Arc};

use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::mesh::Vertex;

pub(crate) const DEPTH_BITS: u8 = 24;

pub(crate) struct Camera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan_offset: glam::Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: -0.85,
            pitch: 0.5,
            zoom: 1.0,
            pan_offset: glam::Vec2::ZERO,
        }
    }
}

impl Camera {
    pub(crate) fn orbit(&mut self, delta: egui::Vec2) {
        self.yaw = (self.yaw - delta.x).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + delta.y).clamp(-1.55, 1.55);
    }

    pub(crate) fn zoom(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.15, 15.0);
    }

    fn half_height(&self, aspect: f32) -> f32 {
        1.25 / (self.zoom * aspect.min(1.0))
    }

    pub(crate) fn pan(&mut self, delta: egui::Vec2, viewport: egui::Vec2) {
        if viewport.x > 0.0 && viewport.y > 0.0 {
            let units_per_point = 2.0 * self.half_height(viewport.x / viewport.y) / viewport.y;
            self.pan_offset += glam::vec2(delta.x, -delta.y) * units_per_point;
        }
    }

    fn transform(&self, aspect: f32) -> [f32; 16] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let eye = 3.0 * Vec3::new(cos_yaw * cos_pitch, sin_yaw * cos_pitch, sin_pitch);
        let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Z);
        let half_height = self.half_height(aspect);
        let half_width = half_height * aspect;
        let projection =
            Mat4::orthographic_rh(-half_width, half_width, -half_height, half_height, 0.1, 8.0);
        (projection * Mat4::from_translation(self.pan_offset.extend(0.0)) * view).to_cols_array()
    }

    pub(crate) fn paint(&self, ui: &egui::Ui, rect: egui::Rect, gpu: &Arc<ModelGpu>) {
        if rect.width() > 0.0 && rect.height() > 0.0 {
            let transform = self.transform(rect.width() / rect.height());
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                ModelDraw {
                    gpu: Arc::clone(gpu),
                    transform,
                },
            ));
        }
    }
}

pub(crate) struct ModelGpu {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    vertex_count: u32,
    uniform: wgpu::Buffer,
    camera_binding: wgpu::BindGroup,
}

impl ModelGpu {
    pub(crate) fn update(&self, queue: &wgpu::Queue, start: usize, vertices: &[Vertex]) {
        queue.write_buffer(
            &self.vertices,
            (start * size_of::<Vertex>()) as u64,
            bytemuck::cast_slice(vertices),
        );
    }

    pub(crate) fn new(
        render_state: &egui_wgpu::RenderState,
        mesh: &[Vertex],
    ) -> Result<Self, &'static str> {
        let device = &render_state.device;
        let vertex_count =
            u32::try_from(mesh.len()).map_err(|_| "The model is too large to render.")?;
        let data = bytemuck::cast_slice(mesh);
        if data.len() as u64 > device.limits().max_buffer_size {
            return Err("The model exceeds the graphics device's buffer size.");
        }

        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Model vertices"),
            contents: data,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Camera transform"),
            size: size_of::<[f32; 16]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Model shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("viewport.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Model pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 3 => Float32x2, 1 => Float32x3, 2 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(render_state.target_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let camera_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Model camera binding"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Ok(Self {
            pipeline,
            vertices,
            vertex_count,
            uniform,
            camera_binding,
        })
    }
}

struct ModelDraw {
    gpu: Arc<ModelGpu>,
    transform: [f32; 16],
}

impl egui_wgpu::CallbackTrait for ModelDraw {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        _resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        queue.write_buffer(&self.gpu.uniform, 0, bytemuck::bytes_of(&self.transform));
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        pass.set_pipeline(&self.gpu.pipeline);
        pass.set_bind_group(0, &self.gpu.camera_binding, &[]);
        pass.set_vertex_buffer(0, self.gpu.vertices.slice(..));
        pass.draw(0..self.gpu.vertex_count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_follows_drag_in_viewport_points() {
        for size in [egui::vec2(320., 640.), egui::vec2(800., 480.)] {
            for zoom in [0.2, 1., 10.] {
                let mut camera = Camera::default();
                camera.zoom(zoom);
                camera.orbit(egui::vec2(0.4, -0.7));
                let project = |camera: &Camera| {
                    let matrix = Mat4::from_cols_array(&camera.transform(size.x / size.y));
                    let point = matrix.project_point3(Vec3::new(0.1, 0.2, 0.3));
                    egui::vec2(point.x * size.x, -point.y * size.y) * 0.5
                };
                let start = project(&camera);
                let delta = egui::vec2(-37., 19.);
                camera.pan(delta, size);
                assert!((project(&camera) - start - delta).length() < 0.001);
            }
        }
    }
}
