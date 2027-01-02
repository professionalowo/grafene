use grafene_shared::Size;
use leptos::{html, prelude::*};
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};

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
pub(super) fn on_resize(canvas: NodeRef<html::Canvas>, run: impl Fn(Size<u32>) + 'static) {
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
