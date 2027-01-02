mod device;
mod palette;
mod scene;
mod size;

pub use device::Gpu;

use super::motion::Update;
use leptos::{html, prelude::*};
use scene::Scene;
use size::on_resize;
use std::{rc::Rc, sync::Arc};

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
