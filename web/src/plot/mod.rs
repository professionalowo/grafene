mod geometry;
mod motion;
mod svg;
mod webgpu;

pub use geometry::{Curve, Drawing, Point, Position, hit};
pub use motion::Frame;

use leptos::{prelude::*, task::spawn_local};
use motion::animate;
use std::{rc::Rc, sync::Arc};
use svg::SvgPlot;
use webgpu::{Gpu, GpuPlot};

#[derive(Clone)]
pub enum Renderer {
    Starting,
    WebGpu(Rc<Gpu>),
    Svg,
}

#[derive(Clone, Copy)]
pub struct RendererSignal(RwSignal<Renderer, LocalStorage>);

pub fn start_renderer() -> RendererSignal {
    let renderer = RendererSignal(RwSignal::new_local(Renderer::Starting));
    spawn_local(async move {
        let lost = move || {
            renderer.0.try_set(Renderer::Svg);
        };
        let next = match Gpu::new(lost).await {
            Ok(gpu) => Renderer::WebGpu(Rc::new(gpu)),
            Err(e) => {
                leptos::logging::log!("WebGPU is not available, drawing with SVG: {e}");
                Renderer::Svg
            }
        };
        renderer.0.set(next);
    });
    renderer
}

#[component]
pub fn Plot(drawing: Memo<Arc<Drawing>>, line_width: f32) -> impl IntoView {
    let RendererSignal(renderer) = expect_context();
    let (update, progress) = animate(drawing);
    move || match renderer.get() {
        Renderer::Starting => ().into_any(),
        Renderer::WebGpu(gpu) => view! { <GpuPlot gpu update progress line_width /> }.into_any(),
        Renderer::Svg => view! { <SvgPlot update progress line_width /> }.into_any(),
    }
}
