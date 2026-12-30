use crate::{flag, settings};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, prelude::Closure};

#[derive(Clone, Copy)]
pub struct Dark(pub RwSignal<bool>);

const THEME: &str = "data-theme";

fn chosen_theme() -> Option<String> {
    document().document_element()?.get_attribute(THEME)
}

pub fn watch_theme() -> Dark {
    let system = window()
        .match_media("(prefers-color-scheme: dark)")
        .ok()
        .flatten();
    let is_dark = {
        let system = system.clone();
        move || match chosen_theme() {
            Some(theme) => theme == "dark",
            None => system.as_ref().is_some_and(|s| s.matches()),
        }
    };
    let dark = RwSignal::new(is_dark());
    // Same colors as `--surface` in style.css
    Effect::new(move || {
        let color = if dark.get() { "#191919" } else { "#fff" };
        if let Ok(Some(meta)) = document().query_selector("meta[name=theme-color]") {
            let _ = meta.set_attribute("content", color);
        }
    });
    if let Some(system) = system {
        let changed = Closure::<dyn FnMut()>::new(move || dark.set(is_dark()));
        system.set_onchange(Some(changed.as_ref().unchecked_ref()));
        // The listener lasts as long as the page, so its target must too
        changed.forget();
        std::mem::forget(system);
    }
    Dark(dark)
}

#[component]
pub fn ThemeSwitch() -> impl IntoView {
    let dark = expect_context::<Dark>().0;
    let toggle = move |_| {
        let new = !dark.get_untracked();
        let name = if new { "dark" } else { "light" };
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute(THEME, name);
        }
        settings::save("theme", name);
        dark.set(new);
    };
    view! {
        <button class="switch" role="switch" title="Dunkle Darstellung" aria-label="Dunkle Darstellung"
            aria-checked=move || flag(dark.get()) on:click=toggle>
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <circle cx="12" cy="12" r="4.5" />
                <path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
            </svg>
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M21 12.8A9 9 0 1 1 11.2 3 7 7 0 0 0 21 12.8z" />
            </svg>
        </button>
    }
}
