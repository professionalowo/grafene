//! Zeichnet Kurven mit WebGPU. Kann der Browser das nicht, entsteht dasselbe Bild als SVG.
use grafene_shared::Color;
use leptos::{html, prelude::*, task::spawn_local};
use std::{fmt::Write, rc::Rc};
use wasm_bindgen::{JsCast, prelude::Closure};

/// x und y laufen von 0 bis 1, y nach unten. `floor` ist der untere Rand der Flaeche
#[derive(Clone, Copy)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub floor: f32,
}

pub struct Curve {
    pub color: Color,
    /// Deckkraft der Flaeche, 0 = nur Linie
    pub fill: f32,
    /// Zusammenhaengende Stuecke, dazwischen fehlen Messwerte
    pub runs: Vec<Vec<Point>>,
}

/// Stelle im Diagramm in CSS-Pixeln, gemessen von oben links
#[derive(Clone, Copy)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

/// Groesse des Diagramms, beim Zeichnen in Geraetepixeln, sonst in CSS-Pixeln
#[derive(Clone, Copy)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// Wert zwischen `from` und `to`, `share` laeuft von 0 bis 1
fn mix(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// Stueck einer Kurve zwischen zwei Messpunkten, in CSS-Pixeln
struct Segment {
    a: Point,
    z: Point,
}

impl Segment {
    /// Quadrierter Abstand zur Linie, zum Vergleichen braucht es keine Wurzel
    fn distance(&self, Position { x, y }: Position) -> f32 {
        let Self { a, z } = self;
        let (ax, ay) = (a.x - x, a.y - y);
        let (dx, dy) = (z.x - a.x, z.y - a.y);
        let along = -(ax * dx + ay * dy) / (dx * dx + dy * dy).max(1e-6);
        let along = along.clamp(0.0, 1.0);
        (ax + dx * along).powi(2) + (ay + dy * along).powi(2)
    }

    /// Liegt die Stelle in der Flaeche zwischen Linie und Unterkante?
    fn covers(&self, Position { x, y }: Position) -> bool {
        let Self { a, z } = self;
        let share = (x - a.x) / (z.x - a.x);
        let (top, bottom) = (mix(a.y, z.y, share), mix(a.floor, z.floor, share));
        (0.0..=1.0).contains(&share) && (top..=bottom).contains(&y)
    }
}

impl Curve {
    /// Nur Stuecke, die hoechstens `reach` links oder rechts der Stelle liegen
    fn segments(&self, at: Position, size: Size, reach: f32) -> impl Iterator<Item = Segment> {
        let near = move |a: &Point, z: &Point| {
            a.x * size.width - reach <= at.x && at.x <= z.x * size.width + reach
        };
        let scale = move |p: &Point| Point {
            x: p.x * size.width,
            y: p.y * size.height,
            floor: p.floor * size.height,
        };
        self.runs
            .iter()
            // Ein einzelner Punkt ist sein eigenes Stueck
            .flat_map(|run| run.windows(run.len().clamp(1, 2)))
            .map(|points| (&points[0], &points[points.len() - 1]))
            .filter(move |(a, z)| near(a, z))
            .map(move |(a, z)| Segment {
                a: scale(a),
                z: scale(z),
            })
    }

    /// Quadrierter Abstand zur Linie, None ausserhalb der Reichweite
    fn distance(&self, at: Position, size: Size) -> Option<f32> {
        const REACH: f32 = 8.0;
        self.segments(at, size, REACH)
            .map(|segment| segment.distance(at))
            .filter(|distance| *distance <= REACH * REACH)
            .min_by(f32::total_cmp)
    }

    fn covers(&self, at: Position, size: Size) -> bool {
        self.fill > 0.0 && self.segments(at, size, 0.0).any(|s| s.covers(at))
    }
}

/// Welche Kurve liegt an dieser Stelle?
/// Zuerst zaehlt die naechste Linie, danach die Flaeche, in der die Stelle liegt
pub fn hit(curves: &[Curve], at: Position, size: Size) -> Option<usize> {
    // Die letzte Kurve liegt obenauf und gewinnt bei Gleichstand
    let top_down = || curves.iter().enumerate().rev();
    let line = top_down()
        .filter_map(|(i, curve)| Some((i, curve.distance(at, size)?)))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(i, _)| i);
    let area = || top_down().find(|(_, curve)| curve.covers(at, size));
    line.or_else(|| area().map(|(i, _)| i))
}

/// Ueberstand der Zeichenflaeche in CSS-Pixeln, damit Linien am Rand nicht halbiert werden
const PAD: f32 = 2.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
/// Linie (x0 y0 x1 y1), Unterkanten der Flaeche, Farbe, Groesse der Flaeche und halbe Linienbreite
const LAYOUT: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x4, 3 => Float32x3];
const FLOATS: usize = 13;

pub struct Gpu {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
}

#[derive(Clone)]
pub enum Renderer {
    Starting,
    WebGpu(Rc<Gpu>),
    Svg,
}

/// Fuer alle Diagramme gemeinsam, liegt im Kontext der App
pub type RendererSignal = RwSignal<Renderer, LocalStorage>;

pub fn start_renderer() -> RendererSignal {
    let renderer = RwSignal::new_local(Renderer::Starting);
    spawn_local(async move {
        let next = match Gpu::new(renderer).await {
            Ok(gpu) => Renderer::WebGpu(Rc::new(gpu)),
            Err(e) => {
                leptos::logging::log!("WebGPU nicht verfuegbar, zeichne mit SVG: {e}");
                Renderer::Svg
            }
        };
        renderer.set(next);
    });
    renderer
}

impl Gpu {
    async fn new(renderer: RendererSignal) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .map_err(|e| e.to_string())?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| e.to_string())?;
        // Etwa nach einem Absturz des Grafiktreibers
        device.set_device_lost_callback(move |_, _| {
            renderer.try_set(Renderer::Svg);
        });
        let module = device.create_shader_module(wgpu::include_wgsl!("plot.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: (FLOATS * 4) as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &LAYOUT,
                })],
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
        })
    }

    fn draw(&self, surface: &wgpu::Surface, size: (u32, u32), data: &[f32]) {
        surface.configure(
            &self.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                color_space: Default::default(),
                width: size.0,
                height: size.1,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
                view_formats: vec![],
            },
        );
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return,
        };
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            // Puffer der Groesse 0 sind nicht erlaubt
            size: bytes.len().max(4) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buffer, 0, bytes);
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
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
            if !data.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..(data.len() / FLOATS) as u32);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

/// Alle Stuecke in Zeichenreihenfolge, Masse in Geraetepixeln
fn instances(
    curves: &[Curve],
    Size { width, height }: Size,
    scale: f32,
    line_width: f32,
    color: impl Fn(Color) -> [f32; 3],
) -> Vec<f32> {
    let pad = PAD * scale;
    let x = |v: f32| pad + v * (width - 2.0 * pad);
    let y = |v: f32| pad + v * (height - 2.0 * pad);
    // Je Punkt hoechstens ein Stueck Linie und ein Stueck Flaeche
    let points = |c: &Curve| c.runs.iter().map(Vec::len).sum::<usize>();
    let pieces = |c: &Curve| points(c) * if c.fill > 0.0 { 2 } else { 1 };
    let mut out = Vec::with_capacity(curves.iter().map(pieces).sum::<usize>() * FLOATS);
    for curve in curves {
        let [r, g, b] = color(curve.color);
        let mut push = |a: Point, z: Point, alpha: f32, radius: f32| {
            out.extend([x(a.x), y(a.y), x(z.x), y(z.y), y(a.floor), y(z.floor)]);
            // Mit der Deckkraft multipliziert, wie es die Seite beim Mischen erwartet
            out.extend([
                r * alpha,
                g * alpha,
                b * alpha,
                alpha,
                width,
                height,
                radius,
            ]);
        };
        if curve.fill > 0.0 {
            for pair in curve.runs.iter().flat_map(|r| r.windows(2)) {
                push(pair[0], pair[1], curve.fill, 0.0);
            }
        }
        let radius = line_width * scale / 2.0;
        for run in &curve.runs {
            if let [single] = run.as_slice() {
                push(*single, *single, 1.0, radius);
            }
            for pair in run.windows(2) {
                push(pair[0], pair[1], 1.0, radius);
            }
        }
    }
    out
}

/// "rgb(37, 125, 224)" wie vom Browser berechnet
fn parse_rgb(text: &str) -> [f32; 3] {
    let mut parts = text
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|p| p.parse::<f32>().ok());
    [(); 3].map(|()| parts.next().unwrap_or(128.0) / 255.0)
}

/// Zeichnet die Kurven, die erste zuunterst
#[component]
pub fn Plot(curves: StoredValue<Vec<Curve>>, line_width: f32) -> impl IntoView {
    let renderer = expect_context::<RendererSignal>();
    move || match renderer.get() {
        Renderer::Starting => ().into_any(),
        Renderer::WebGpu(gpu) => view! { <GpuPlot gpu curves line_width /> }.into_any(),
        Renderer::Svg => curves.with_value(|c| svg(c, line_width).into_any()),
    }
}

#[component]
fn GpuPlot(gpu: Rc<Gpu>, curves: StoredValue<Vec<Curve>>, line_width: f32) -> impl IntoView {
    let dark = expect_context::<crate::Dark>().0;
    let canvas = NodeRef::<html::Canvas>::new();
    let surface = StoredValue::new_local(None::<wgpu::Surface<'static>>);
    let draw = move || {
        let Some(canvas) = canvas.get_untracked() else {
            return;
        };
        let scale = window().device_pixel_ratio() as f32;
        let pixels = |css: i32| (css as f32 * scale).round() as u32;
        let size = (
            pixels(canvas.client_width()),
            pixels(canvas.client_height()),
        );
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        canvas.set_width(size.0);
        canvas.set_height(size.1);
        // Die Farben stehen in style.css. Aufgeloest gibt sie nur ein echtes Element her
        let style = web_sys::HtmlElement::style(&canvas);
        let color = |color: Color| {
            let _ = style.set_property("color", &color.css());
            let computed = window().get_computed_style(&canvas).ok().flatten();
            let text = computed.and_then(|c| c.get_property_value("color").ok());
            parse_rgb(&text.unwrap_or_default())
        };
        let area = Size {
            width: size.0 as f32,
            height: size.1 as f32,
        };
        let data = curves.with_value(|c| instances(c, area, scale, line_width, color));
        surface.update_value(|surface| {
            if surface.is_none() {
                let target = wgpu::SurfaceTarget::Canvas(canvas.clone());
                *surface = gpu.instance.create_surface(target).ok();
            }
            if let Some(surface) = surface {
                gpu.draw(surface, size, &data);
            }
        });
    };
    let draw = StoredValue::new_local(draw);
    // Meldet sich auch einmal zu Beginn, noch vor dem ersten Bild
    let resized = Closure::<dyn FnMut()>::new(move || {
        draw.try_with_value(|draw| draw());
    });
    let observer = web_sys::ResizeObserver::new(resized.as_ref().unchecked_ref()).ok();
    let observer = StoredValue::new_local((observer, resized));
    Effect::new(move || {
        if let Some(canvas) = canvas.get() {
            observer.with_value(|(o, _)| {
                if let Some(o) = o {
                    o.observe(&canvas);
                }
            });
        }
    });
    Effect::new(move |before: Option<bool>| {
        let dark = dark.get();
        if before.is_some_and(|b| b != dark) {
            draw.with_value(|draw| draw());
        }
        dark
    });
    on_cleanup(move || {
        observer.with_value(|(o, _)| {
            if let Some(o) = o {
                o.disconnect();
            }
        });
    });
    view! { <canvas node_ref=canvas aria-hidden="true"></canvas> }
}

fn line(points: impl Iterator<Item = (f32, f32)>) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.enumerate() {
        let command = if i == 0 { "M" } else { "L" };
        let _ = write!(d, "{command}{:.1} {:.1}", x * 1000.0, y * 1000.0);
    }
    d
}

fn svg(curves: &[Curve], line_width: f32) -> impl IntoView + use<> {
    let paths = curves
        .iter()
        .map(|curve| {
            let (mut stroke, mut area) = (String::new(), String::new());
            for run in &curve.runs {
                let upper = line(run.iter().map(|p| (p.x, p.y)));
                stroke.push_str(&upper);
                if run.len() == 1 {
                    // Strich der Laenge 0 ergibt einen Punkt
                    stroke.push_str("h0");
                } else if curve.fill > 0.0 {
                    let lower = line(run.iter().rev().map(|p| (p.x, p.floor)));
                    let _ = write!(area, "{upper}L{}Z", &lower[1..]);
                }
            }
            let color = curve.color.css();
            view! {
                <path d=area fill=color.clone() fill-opacity=curve.fill.to_string() />
                <path d=stroke fill="none" stroke=color stroke-width=line_width.to_string() />
            }
        })
        .collect_view();
    view! {
        <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">{paths}</svg>
    }
}
