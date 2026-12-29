mod geometry;
mod svg;
mod webgpu;

pub use geometry::{Curve, Point, Position, hit};

use leptos::{prelude::*, task::spawn_local};
use std::rc::Rc;
use svg::svg;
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

/// The first curve is at the bottom
#[component]
pub fn Plot(curves: StoredValue<Box<[Curve]>>, line_width: f32) -> impl IntoView {
    let RendererSignal(renderer) = expect_context();
    move || match renderer.get() {
        Renderer::Starting => ().into_any(),
        Renderer::WebGpu(gpu) => view! { <GpuPlot gpu curves line_width /> }.into_any(),
        Renderer::Svg => curves.with_value(|c| svg(c, line_width).into_any()),
    }
}
