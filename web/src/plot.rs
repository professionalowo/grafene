//! Zeichnet Kurven mit WebGPU. Kann der Browser das nicht, entsteht dasselbe Bild als SVG.
use grafene_shared::{Color, Size};
use leptos::{html, prelude::*, task::spawn_local};
use std::{fmt::Write, rc::Rc};
use wasm_bindgen::{JsCast, prelude::Closure};

/// x und y laufen von 0 bis 1, y nach unten. `floor` ist der untere Rand der Flaeche
#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub runs: Box<[Box<[Point]>]>,
}

/// Stelle, gemessen von oben links: in CSS-Pixeln, bei `line` als Anteil von 0 bis 1
#[derive(Clone, Copy)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Point {
    /// Stelle auf der Linie
    const fn top(&self) -> Position {
        Position {
            x: self.x,
            y: self.y,
        }
    }

    /// Stelle darunter, an der die Flaeche endet
    const fn bottom(&self) -> Position {
        Position {
            x: self.x,
            y: self.floor,
        }
    }
}

/// Wert zwischen `from` und `to`, `share` laeuft von 0 bis 1
const fn mix(from: f32, to: f32, share: f32) -> f32 {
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
    /// Anfang und Ende aller Stuecke, ein einzelner Punkt ist sein eigenes
    fn pairs(&self) -> impl Iterator<Item = (&Point, &Point)> {
        self.runs
            .iter()
            .flat_map(|run| run.windows(run.len().clamp(1, 2)))
            .map(|points| (&points[0], &points[points.len() - 1]))
    }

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
        self.pairs()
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
/// Muss zu Instance passen
const LAYOUT: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x4, 3 => Float32x3];

/// Ein Kurvenstueck, wie es der Shader bekommt, Masse in Geraetepixeln
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    /// x0 y0 x1 y1
    ends: [f32; 4],
    floors: [f32; 2],
    /// Mit der Deckkraft multipliziert, wie es die Seite beim Mischen erwartet
    color: [f32; 4],
    canvas: [f32; 2],
    /// Halbe Linienbreite, 0 fuellt stattdessen die Flaeche
    radius: f32,
}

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
#[derive(Clone, Copy)]
pub struct RendererSignal(RwSignal<Renderer, LocalStorage>);

pub fn start_renderer() -> RendererSignal {
    let renderer = RendererSignal(RwSignal::new_local(Renderer::Starting));
    spawn_local(async move {
        let next = match Gpu::new(renderer).await {
            Ok(gpu) => Renderer::WebGpu(Rc::new(gpu)),
            Err(e) => {
                leptos::logging::log!("WebGPU nicht verfuegbar, zeichne mit SVG: {e}");
                Renderer::Svg
            }
        };
        renderer.0.set(next);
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
            renderer.0.try_set(Renderer::Svg);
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
                    array_stride: size_of::<Instance>() as u64,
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

    fn draw(&self, surface: &wgpu::Surface, size: Size<u32>, instances: &[Instance]) {
        surface.configure(
            &self.device,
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
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return,
        };
        let bytes: &[u8] = bytemuck::cast_slice(instances);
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
            if !instances.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..instances.len() as u32);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

/// Anteil von 0 bis 1 als Stelle auf einer Kante, mit `pad` Abstand an beiden Enden
const fn inset(share: f32, length: f32, pad: f32) -> f32 {
    mix(pad, length - pad, share)
}

/// Alle Stuecke in Zeichenreihenfolge, je Kurve erst die Flaeche, dann die Linie
fn instances(
    curves: &[Curve],
    Size { width, height }: Size,
    scale: f32,
    line_width: f32,
    color: impl Fn(Color) -> [f32; 3],
) -> Box<[Instance]> {
    let pad = PAD * scale;
    let x = |share| inset(share, width, pad);
    let y = |share| inset(share, height, pad);
    // Genau passend, damit am Ende nichts umkopiert wird
    let count = |c: &Curve| c.pairs().count() * if c.fill > 0.0 { 2 } else { 1 };
    let mut out = Vec::with_capacity(curves.iter().map(count).sum());
    for curve in curves {
        let [r, g, b] = color(curve.color);
        let mut push = |alpha: f32, radius: f32| {
            out.extend(curve.pairs().map(|(a, z)| Instance {
                ends: [x(a.x), y(a.y), x(z.x), y(z.y)],
                floors: [y(a.floor), y(z.floor)],
                color: [r * alpha, g * alpha, b * alpha, alpha],
                canvas: [width, height],
                radius,
            }));
        };
        if curve.fill > 0.0 {
            push(curve.fill, 0.0);
        }
        push(1.0, line_width * scale / 2.0);
    }
    out.into_boxed_slice()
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
pub fn Plot(curves: StoredValue<Box<[Curve]>>, line_width: f32) -> impl IntoView {
    let RendererSignal(renderer) = expect_context();
    move || match renderer.get() {
        Renderer::Starting => ().into_any(),
        Renderer::WebGpu(gpu) => view! { <GpuPlot gpu curves line_width /> }.into_any(),
        Renderer::Svg => curves.with_value(|c| svg(c, line_width).into_any()),
    }
}

/// Die Farben stehen in style.css. Aufgeloest gibt sie nur ein echtes Element her
fn resolve(canvas: &web_sys::HtmlCanvasElement, color: Color) -> [f32; 3] {
    let style = web_sys::HtmlElement::style(canvas);
    let _ = style.set_property("color", &color.css());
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

/// Zeichenflaechen gibt es nur im Browser. So laufen die Tests auch ohne
#[cfg(not(target_arch = "wasm32"))]
fn create_surface(
    _: &wgpu::Instance,
    _: &web_sys::HtmlCanvasElement,
) -> Option<wgpu::Surface<'static>> {
    None
}

/// Passt die Aufloesung an und zeichnet. Die Zeichenflaeche entsteht beim ersten Mal
fn paint(
    gpu: &Gpu,
    canvas: &web_sys::HtmlCanvasElement,
    surface: &mut Option<wgpu::Surface<'static>>,
    curves: &[Curve],
    line_width: f32,
) {
    let scale = window().device_pixel_ratio() as f32;
    let pixels = |css: i32| (css as f32 * scale).round() as u32;
    let (width, height) = (
        pixels(canvas.client_width()),
        pixels(canvas.client_height()),
    );
    if width == 0 || height == 0 {
        return;
    }
    canvas.set_width(width);
    canvas.set_height(height);
    if surface.is_none() {
        *surface = create_surface(&gpu.instance, canvas);
    }
    if let Some(surface) = surface {
        let size = Size {
            width: width as f32,
            height: height as f32,
        };
        let color = |color| resolve(canvas, color);
        let instances = instances(curves, size, scale, line_width, color);
        gpu.draw(surface, Size { width, height }, &instances);
    }
}

/// Ruft `run` bei jeder Groessenaenderung auf, auch einmal zu Beginn noch vor dem ersten Bild
fn on_resize(canvas: NodeRef<html::Canvas>, run: impl Fn() + 'static) {
    let resized = Closure::<dyn FnMut()>::new(run);
    let observer = web_sys::ResizeObserver::new(resized.as_ref().unchecked_ref()).ok();
    // Der Closure muss so lange leben wie der Beobachter
    let observer = StoredValue::new_local((observer, resized));
    Effect::new(move || {
        observer.with_value(|(observer, _)| {
            if let (Some(observer), Some(canvas)) = (observer, canvas.get()) {
                observer.observe(&canvas);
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
fn GpuPlot(gpu: Rc<Gpu>, curves: StoredValue<Box<[Curve]>>, line_width: f32) -> impl IntoView {
    let dark = expect_context::<crate::Dark>().0;
    let canvas = NodeRef::<html::Canvas>::new();
    let surface = StoredValue::new_local(None);
    let draw = StoredValue::new_local(move || {
        if let Some(canvas) = canvas.get_untracked() {
            surface.update_value(|surface| {
                curves.with_value(|curves| paint(&gpu, &canvas, surface, curves, line_width));
            });
        }
    });
    on_resize(canvas, move || {
        draw.try_with_value(|draw| draw());
    });
    // Hell und Dunkel haben eigene Farben
    Effect::new(move |before: Option<bool>| {
        let dark = dark.get();
        if before.is_some_and(|b| b != dark) {
            draw.with_value(|draw| draw());
        }
        dark
    });
    view! { <canvas node_ref=canvas aria-hidden="true"></canvas> }
}

/// Wie ein SVG-Pfad zum naechsten Punkt kommt
#[derive(Clone, Copy)]
enum Command {
    /// Hinspringen, ohne zu zeichnen
    Move,
    /// Linie von der letzten Stelle ziehen
    Line,
}

impl Command {
    const fn letter(self) -> char {
        match self {
            Self::Move => 'M',
            Self::Line => 'L',
        }
    }
}

/// Haengt eine Linie an den Pfad an, `command` gilt fuer den ersten Punkt
fn line(path: &mut impl Write, mut command: Command, points: impl Iterator<Item = Position>) {
    for Position { x, y } in points {
        let _ = write!(
            path,
            "{}{:.1} {:.1}",
            command.letter(),
            x * 1000.0,
            y * 1000.0
        );
        command = Command::Line;
    }
}

fn svg(curves: &[Curve], line_width: f32) -> impl IntoView + use<> {
    let paths = curves
        .iter()
        .map(|curve| {
            let (mut stroke, mut area) = (String::new(), String::new());
            for run in &curve.runs {
                let start = stroke.len();
                let upper = run.iter().map(Point::top);
                line(&mut stroke, Command::Move, upper);
                if run.len() == 1 {
                    // Strich der Laenge 0 ergibt einen Punkt
                    stroke.push_str("h0");
                } else if curve.fill > 0.0 {
                    // Oben hin wie die Linie, unten zurueck
                    area.push_str(&stroke[start..]);
                    let lower = run.iter().rev().map(Point::bottom);
                    line(&mut area, Command::Line, lower);
                    area.push('Z');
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

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 100.0,
        height: 100.0,
    };

    /// Waagrechte Kurve ueber die ganze Breite, die Flaeche reicht bis `floor`
    fn flat(y: f32, floor: f32, fill: f32) -> Curve {
        let point = |x| Point { x, y, floor };
        Curve {
            color: Color::Blue,
            fill,
            runs: Box::from([Box::from([point(0.0), point(0.5), point(1.0)])]),
        }
    }

    fn at(x: f32, y: f32) -> Position {
        Position { x, y }
    }

    #[test]
    fn linie_treffen() {
        let curves = [flat(0.2, 1.0, 0.0), flat(0.3, 1.0, 0.0)];
        assert_eq!(hit(&curves, at(50.0, 22.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(50.0, 28.0), SIZE), Some(1));
        // Bis 8 Pixel daneben zaehlt noch
        assert_eq!(hit(&curves, at(50.0, 38.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(50.0, 39.0), SIZE), None);
        // Bei Gleichstand gewinnt die obere
        let same = [flat(0.2, 1.0, 0.0), flat(0.2, 1.0, 0.0)];
        assert_eq!(hit(&same, at(50.0, 20.0), SIZE), Some(1));
        assert_eq!(hit(&[], at(50.0, 20.0), SIZE), None);
    }

    #[test]
    fn flaeche_treffen() {
        // Gestapelt: die zweite Kurve liegt auf der ersten
        let curves = [flat(0.6, 1.0, 0.35), flat(0.2, 0.6, 0.35)];
        assert_eq!(hit(&curves, at(25.0, 80.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(25.0, 40.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(25.0, 5.0), SIZE), None);
        // Nah an der Linie zaehlt sie, auch wenn die Stelle in der anderen Flaeche liegt
        assert_eq!(hit(&curves, at(25.0, 57.0), SIZE), Some(0));
    }

    #[test]
    fn einzelner_punkt() {
        let point = Point {
            x: 0.5,
            y: 0.5,
            floor: 1.0,
        };
        let curve = Curve {
            runs: Box::from([Box::from([point])]),
            ..flat(0.0, 1.0, 0.0)
        };
        assert!(curve.pairs().eq([(&point, &point)]));
        assert_eq!(hit(&[curve], at(53.0, 50.0), SIZE), Some(0));
    }

    #[test]
    fn stuecke_fuer_den_shader() {
        let curves = [flat(0.0, 1.0, 0.5)];
        let out = instances(&curves, SIZE, 1.0, 3.0, |_| [1.0, 0.5, 0.0]);
        // Zwei Stuecke, erst als Flaeche, dann als Linie
        let radius: Vec<_> = out.iter().map(|i| i.radius).collect();
        assert_eq!(radius, [0.0, 0.0, 1.5, 1.5]);
        // Der Rand bleibt frei
        assert_eq!(out[0].ends, [PAD, PAD, 50.0, PAD]);
        assert_eq!(out[1].floors, [100.0 - PAD; 2]);
        assert_eq!(out[0].color, [0.5, 0.25, 0.0, 0.5]);
        assert_eq!(out[2].color, [1.0, 0.5, 0.0, 1.0]);
        // Ohne Flaeche nur die Linie
        let line = instances(&[flat(0.0, 1.0, 0.0)], SIZE, 1.0, 3.0, |_| [0.0; 3]);
        assert_eq!(line.len(), 2);
    }

    #[test]
    fn farbe_lesen() {
        assert_eq!(parse_rgb("rgb(255, 0, 51)"), [1.0, 0.0, 0.2]);
        assert_eq!(parse_rgb("rgba(255, 0, 51, 0.5)"), [1.0, 0.0, 0.2]);
        // Unlesbar wird Grau
        assert_eq!(parse_rgb(""), [128.0 / 255.0; 3]);
    }

    #[test]
    fn svg_pfad() {
        let mut path = String::new();
        let points = [at(0.0, 0.5), at(0.5, 0.25), at(1.0, 1.0)];
        line(&mut path, Command::Move, points.into_iter());
        assert_eq!(path, "M0.0 500.0L500.0 250.0L1000.0 1000.0");
    }
}
