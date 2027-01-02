use super::palette::{Palette, resolve};
use grafene_shared::Color;
use std::cell::Cell;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error(transparent)]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error(transparent)]
    Device(#[from] wgpu::RequestDeviceError),
}

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

pub struct Gpu {
    pub(super) instance: wgpu::Instance,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) pipeline: wgpu::RenderPipeline,
    /// With the theme it belongs to
    palette: Cell<Option<(bool, Palette)>>,
}

impl Gpu {
    /// `lost` runs if the graphics device fails later
    pub async fn new(lost: impl Fn() + Send + 'static) -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await?;
        device.set_device_lost_callback(move |_, _| lost());
        let module = device.create_shader_module(wgpu::include_wgsl!("plot.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            instance,
            device,
            queue,
            pipeline,
            palette: Cell::new(None),
        })
    }

    /// Resolving colors makes the browser recalculate styles, so all plots share the result
    pub(super) fn palette(&self, dark: bool, canvas: &web_sys::HtmlCanvasElement) -> Palette {
        if let Some((theme, palette)) = self.palette.get()
            && theme == dark
        {
            return palette;
        }
        let mut palette = Palette::default();
        for (color, _) in Color::ALL {
            palette[color as usize] = resolve(canvas, color);
        }
        self.palette.set(Some((dark, palette)));
        palette
    }

    pub(super) fn buffer<T: bytemuck::Pod>(
        &self,
        content: &[T],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of_val(content) as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&buffer, 0, bytemuck::cast_slice(content));
        buffer
    }
}
