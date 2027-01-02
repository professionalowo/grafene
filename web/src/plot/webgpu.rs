use super::{geometry::Curve, motion::Update};
use grafene_shared::{Color, Size};
use leptos::{html, prelude::*};
use std::{cell::Cell, rc::Rc, sync::Arc};
use thiserror::Error;
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};

#[derive(Debug, Error)]
pub enum GpuError {
    #[error(transparent)]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error(transparent)]
    Device(#[from] wgpu::RequestDeviceError),
}

/// Margin in CSS pixels, so lines at the edge are not cut in half
const PAD: f32 = 2.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

type Palette = [[f32; 3]; Color::ALL.len()];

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

pub struct Gpu {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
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
    fn palette(&self, dark: bool, canvas: &web_sys::HtmlCanvasElement) -> Palette {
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

    fn buffer<T: bytemuck::Pod>(&self, content: &[T], usage: wgpu::BufferUsages) -> wgpu::Buffer {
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

struct Curves {
    points: wgpu::Buffer,
    styles: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    count: u32,
}

/// What the graphics card keeps for one plot
struct Scene {
    surface: wgpu::Surface<'static>,
    view: wgpu::Buffer,
    size: Size<u32>,
    /// `None` if there is nothing to draw
    curves: Option<Curves>,
}

impl Scene {
    fn new(gpu: &Gpu, canvas: &web_sys::HtmlCanvasElement) -> Option<Self> {
        let view = [<View as bytemuck::Zeroable>::zeroed()];
        Some(Self {
            surface: create_surface(&gpu.instance, canvas)?,
            view: gpu.buffer(&view, wgpu::BufferUsages::UNIFORM),
            size: Size::default(),
            curves: None,
        })
    }

    fn load(&mut self, gpu: &Gpu, update: &Update, palette: &Palette) {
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

    fn resize(&mut self, gpu: &Gpu, size: Size<u32>) {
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

    fn draw(&self, gpu: &Gpu, line_width: f32, progress: f32) {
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

/// Parses `rgb(37, 125, 224)`
fn parse_rgb(text: &str) -> [f32; 3] {
    let mut parts = text
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|p| p.parse::<f32>().ok());
    [(); 3].map(|()| parts.next().unwrap_or(128.0) / 255.0)
}

/// style.css defines the colors, only a real element can resolve them
fn resolve(canvas: &web_sys::HtmlCanvasElement, color: Color) -> [f32; 3] {
    let style = web_sys::HtmlElement::style(canvas);
    let _ = style.set_property("color", color.css());
    let computed = window().get_computed_style(canvas).ok().flatten();
    let text = computed.and_then(|c| c.get_property_value("color").ok());
    parse_rgb(&text.unwrap_or_default())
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

/// Safari does not report sizes in device pixels
fn reports_device_pixels() -> bool {
    let get = |target: &JsValue, key: &str| js_sys::Reflect::get(target, &key.into());
    get(&window(), "ResizeObserverEntry")
        .and_then(|class| get(&class, "prototype"))
        .and_then(|prototype| js_sys::Reflect::has(&prototype, &"devicePixelContentBoxSize".into()))
        .unwrap_or(false)
}

/// Only the browser knows how it rounds the canvas to whole device pixels
fn exact_size(entries: &js_sys::Array) -> Option<Size<u32>> {
    let entry = entries
        .get(0)
        .unchecked_into::<web_sys::ResizeObserverEntry>();
    let size = entry
        .device_pixel_content_box_size()
        .get(0)
        .dyn_into::<web_sys::ResizeObserverSize>()
        .ok()?;
    Some(Size {
        width: size.inline_size() as u32,
        height: size.block_size() as u32,
    })
}

fn rounded_size(canvas: &web_sys::HtmlCanvasElement) -> Size<u32> {
    let scale = window().device_pixel_ratio();
    let pixels = |css: i32| (f64::from(css) * scale).round() as u32;
    Size {
        width: pixels(canvas.client_width()),
        height: pixels(canvas.client_height()),
    }
}

/// `run` gets the size in device pixels, also once before the first frame
fn on_resize(canvas: NodeRef<html::Canvas>, run: impl Fn(Size<u32>) + 'static) {
    let exact = reports_device_pixels();
    let resized = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries| {
        let size = if exact {
            exact_size(&entries)
        } else {
            canvas.get_untracked().map(|canvas| rounded_size(&canvas))
        };
        if let Some(size) = size.filter(|size| size.width > 0 && size.height > 0) {
            run(size);
        }
    });
    let observer = web_sys::ResizeObserver::new(resized.as_ref().unchecked_ref()).ok();
    // The closure must live as long as the observer
    let observer = StoredValue::new_local((observer, resized));
    Effect::new(move || {
        observer.with_value(|(observer, _)| {
            if let (Some(observer), Some(canvas)) = (observer, canvas.get()) {
                let options = web_sys::ResizeObserverOptions::new();
                if exact {
                    options.set_box(web_sys::ResizeObserverBoxOptions::DevicePixelContentBox);
                }
                observer.observe_with_options(&canvas, &options);
            }
        });
    });
    on_cleanup(move || {
        observer.with_value(|(observer, _)| {
            if let Some(observer) = observer {
                observer.disconnect();
            }
        });
    });
}

#[component]
pub fn GpuPlot(
    gpu: Rc<Gpu>,
    update: Memo<Arc<Update>>,
    progress: ReadSignal<f32>,
    line_width: f32,
) -> impl IntoView {
    let dark = expect_context::<crate::theme::Dark>().0;
    let canvas = NodeRef::<html::Canvas>::new();
    let scene = StoredValue::new_local(None::<Scene>);
    on_resize(canvas, {
        let gpu = Rc::clone(&gpu);
        move |size| {
            let Some(canvas) = canvas.get_untracked() else {
                return;
            };
            scene.try_update_value(|scene| {
                if scene.is_none() {
                    *scene = Scene::new(&gpu, &canvas);
                    if let Some(scene) = scene {
                        let palette = gpu.palette(dark.get_untracked(), &canvas);
                        update.with_untracked(|u| scene.load(&gpu, u, &palette));
                    }
                }
                if let Some(scene) = scene {
                    scene.resize(&gpu, size);
                    scene.draw(&gpu, line_width, progress.get_untracked());
                }
            });
        }
    });
    Effect::new(move |loaded: Option<(Arc<Update>, bool)>| {
        let (update, dark, progress) = (update.get(), dark.get(), progress.get());
        let current =
            loaded.is_some_and(|(old, theme)| Arc::ptr_eq(&old, &update) && theme == dark);
        scene.update_value(|scene| {
            if let (Some(scene), Some(canvas)) = (scene, canvas.get_untracked()) {
                if !current {
                    scene.load(&gpu, &update, &gpu.palette(dark, &canvas));
                }
                scene.draw(&gpu, line_width, progress);
            }
        });
        (update, dark)
    });
    view! { <canvas node_ref=canvas aria-hidden="true"></canvas> }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{geometry::tests::flat, motion::tests::resting};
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

    #[test]
    fn parses_color() {
        assert_eq!(parse_rgb("rgb(255, 0, 51)"), [1.0, 0.0, 0.2]);
        assert_eq!(parse_rgb("rgba(255, 0, 51, 0.5)"), [1.0, 0.0, 0.2]);
        assert_eq!(parse_rgb(""), [128.0 / 255.0; 3]);
    }
}
