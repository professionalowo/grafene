use super::{
    device::{FORMAT, Gpu},
    palette::Palette,
};
use crate::plot::{geometry::Curve, motion::Update};
use grafene_shared::Size;
use leptos::prelude::window;

/// Margin in CSS pixels, so lines at the edge are not cut in half
const PAD: f32 = 2.0;

// The structs must match those in plot.wgsl, a test compares them

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct View {
    size: [f32; 2],
    pad: f32,
    radius: f32,
    progress: f32,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Point {
    x: f32,
    y: f32,
    floor: f32,
    start: u32,
    old_y: f32,
    old_floor: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Style {
    color: [f32; 3],
    fill: f32,
    first: u32,
    end: u32,
    padding: [u32; 2],
}

struct Curves {
    points: wgpu::Buffer,
    styles: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    count: u32,
}

/// What the graphics card keeps for one plot
pub(super) struct Scene {
    surface: wgpu::Surface<'static>,
    view: wgpu::Buffer,
    size: Size<u32>,
    /// `None` if there is nothing to draw
    curves: Option<Curves>,
}

impl Scene {
    pub fn new(gpu: &Gpu, canvas: &web_sys::HtmlCanvasElement) -> Option<Self> {
        let view = [<View as bytemuck::Zeroable>::zeroed()];
        Some(Self {
            surface: create_surface(&gpu.instance, canvas)?,
            view: gpu.buffer(&view, wgpu::BufferUsages::UNIFORM),
            size: Size::default(),
            curves: None,
        })
    }

    pub fn load(&mut self, gpu: &Gpu, update: &Update, palette: &Palette) {
        let curves = &update.drawing.curves;
        let (points, styles) = (points(update), styles(curves, palette));
        if points.is_empty() {
            self.curves = None;
            return;
        }
        let fits = |old: &&Curves| {
            old.points.size() == size_of_val(&*points) as u64
                && old.styles.size() == size_of_val(&*styles) as u64
        };
        if let Some(old) = self.curves.as_ref().filter(fits) {
            gpu.queue
                .write_buffer(&old.points, 0, bytemuck::cast_slice(&points));
            gpu.queue
                .write_buffer(&old.styles, 0, bytemuck::cast_slice(&styles));
            return;
        }
        let points = gpu.buffer(&points, wgpu::BufferUsages::STORAGE);
        let styles = gpu.buffer(&styles, wgpu::BufferUsages::STORAGE);
        let buffers = [&self.view, &points, &styles];
        let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &gpu.pipeline.get_bind_group_layout(0),
            entries: &[0, 1, 2].map(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: buffers[i].as_entire_binding(),
            }),
        });
        self.curves = Some(Curves {
            points,
            styles,
            bindings,
            count: curves.len() as u32,
        });
    }

    pub fn resize(&mut self, gpu: &Gpu, size: Size<u32>) {
        self.size = size;
        // Also sets the size of the canvas
        self.surface.configure(
            &gpu.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                color_space: Default::default(),
                width: size.width,
                height: size.height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
                view_formats: vec![],
            },
        );
    }

    pub fn draw(&self, gpu: &Gpu, line_width: f32, progress: f32) {
        let pixels = window().device_pixel_ratio() as f32;
        let view = View {
            size: [self.size.width as f32, self.size.height as f32],
            pad: PAD * pixels,
            radius: line_width * pixels / 2.0,
            progress,
            padding: 0,
        };
        gpu.queue
            .write_buffer(&self.view, 0, bytemuck::bytes_of(&view));
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some(curves) = &self.curves {
                pass.set_pipeline(&gpu.pipeline);
                pass.set_bind_group(0, &curves.bindings, &[]);
                pass.draw(0..3, 0..curves.count);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
    }
}

fn points(update: &Update) -> Box<[Point]> {
    let runs = || update.drawing.curves.iter().flat_map(|curve| &curve.runs);
    let mut points = Vec::with_capacity(runs().map(|run| run.len()).sum());
    for run in runs() {
        let paths = update.paths(run).enumerate();
        points.extend(paths.map(|(i, (old, new))| Point {
            x: new.x,
            y: new.y,
            floor: new.floor,
            start: u32::from(i == 0),
            old_y: old.y,
            old_floor: old.floor,
        }));
    }
    points.into_boxed_slice()
}

fn styles(curves: &[Curve], palette: &Palette) -> Box<[Style]> {
    let mut end = 0;
    let style = |curve: &Curve| {
        let first = end;
        end += curve.runs.iter().map(|run| run.len() as u32).sum::<u32>();
        Style {
            color: palette[curve.color as usize],
            fill: curve.fill,
            first,
            end,
            padding: [0; 2],
        }
    };
    curves.iter().map(style).collect()
}

#[cfg(target_arch = "wasm32")]
fn create_surface(
    instance: &wgpu::Instance,
    canvas: &web_sys::HtmlCanvasElement,
) -> Option<wgpu::Surface<'static>> {
    let target = wgpu::SurfaceTarget::Canvas(canvas.clone());
    instance.create_surface(target).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn create_surface(
    _: &wgpu::Instance,
    _: &web_sys::HtmlCanvasElement,
) -> Option<wgpu::Surface<'static>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{geometry::tests::flat, motion::tests::resting};
    use grafene_shared::Color;
    use std::mem::offset_of;

    #[test]
    fn points_and_styles() {
        let mut gap = flat(0.5, 1.0, 0.0);
        let run = gap.runs[0].clone();
        gap.runs.push(run);
        let curves = [flat(0.0, 1.0, 0.5), gap];

        let update = resting(curves);
        let points = points(&update);
        let starts: Vec<_> = points.iter().map(|p| p.start).collect();
        assert_eq!(starts, [1, 0, 0, 1, 0, 0, 1, 0, 0]);
        assert_eq!((points[1].x, points[1].y, points[1].floor), (0.5, 0.0, 1.0));

        let mut palette = Palette::default();
        palette[Color::Blue as usize] = [0.1, 0.2, 0.3];
        let styles = styles(&update.drawing.curves, &palette);
        let ranges: Vec<_> = styles.iter().map(|s| (s.first, s.end)).collect();
        assert_eq!(ranges, [(0, 3), (3, 9)]);
        assert_eq!((styles[0].color, styles[0].fill), ([0.1, 0.2, 0.3], 0.5));
    }

    #[test]
    fn shader_is_valid_and_matches() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};

        let source = include_str!("plot.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));

        let layout = |name: &str| {
            let mut types = module.types.iter().map(|(_, t)| t);
            let found = types.find(|t| t.name.as_deref() == Some(name)).unwrap();
            let naga::TypeInner::Struct { members, span } = &found.inner else {
                panic!("{name} is not a struct");
            };
            let offsets: Vec<_> = members.iter().map(|m| m.offset as usize).collect();
            (offsets, *span as usize)
        };
        macro_rules! same {
            ($name:ident: $($field:ident),+) => {
                let rust = (vec![$(offset_of!($name, $field)),+], size_of::<$name>());
                assert_eq!(layout(stringify!($name)), rust);
            };
        }
        same!(View: size, pad, radius, progress);
        same!(Point: x, y, floor, start, old_y, old_floor);
        same!(Style: color, fill, first, end);
    }
}
