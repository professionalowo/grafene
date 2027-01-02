mod curves;
mod lines;
mod selection;
mod spark;
mod table;

pub use spark::Sparkline;
pub use table::Table;

use crate::flag;
use grafene_shared::{Color, Grid, Panel, format::format};
use leptos::prelude::*;
use lines::Lines;
use selection::{Shown, toggle};
use std::sync::Arc;
use wasm_bindgen::JsCast;

pub fn swatch(color: Color, area: bool) -> impl IntoView {
    view! { <i class=if area { "swatch area" } else { "swatch" } style:background=color.css()></i> }
}

/// Clicks and context menus are pointer events in browsers as well
fn is_touch(event: &web_sys::MouseEvent) -> bool {
    event
        .dyn_ref::<web_sys::PointerEvent>()
        .is_some_and(|e| e.pointer_type() == "touch")
}

/// `only` holds the names of the shown series, empty shows all
#[component]
pub fn Chart(
    panel: Memo<Arc<Panel>>,
    grid: Memo<Grid>,
    hover: RwSignal<Option<usize>>,
    only: RwSignal<Vec<Arc<str>>>,
) -> impl IntoView {
    let names = Memo::new(move |_| -> Vec<Arc<str>> {
        panel.with(|p| p.data.series().iter().map(|s| s.name.clone()).collect())
    });
    // A selected series can disappear from the data
    let shown = Memo::new(move |_| {
        let mut shown = only.get();
        names.with(|names| shown.retain(|n| names.contains(n)));
        shown
    });
    let choose = Callback::new(move |(name, several): (Arc<str>, bool)| {
        let shown = shown.get_untracked();
        only.set(names.with_untracked(|names| toggle(shown, names, name, several)));
    });
    let selectable = Memo::new(move |_| names.with(|names| names.len() > 1));
    let legend = move || {
        let panel = panel.get();
        let items = panel.data.series().iter().map(|s| {
            let current = s
                .points
                .iter()
                .rev()
                .find_map(|p| *p)
                .map(|v| format(v.into(), panel.unit, None));
            let name = s.name.clone();
            let active = {
                let name = name.clone();
                move || shown.with(|s| s.is_empty() || s.contains(&name))
            };
            view! {
                <button aria-pressed=move || flag(active())
                    title="Nur diese Kurve zeigen, mit Strg mehrere wählen"
                    on:click=move |e| {
                        // Touch has no modifier keys: the first tap selects, further taps add
                        let more = is_touch(&e) && shown.with_untracked(|s| !s.is_empty());
                        let several = more || e.ctrl_key() || e.meta_key() || e.shift_key();
                        choose.run((name.clone(), several));
                    }>
                    {swatch(s.color, panel.stacked)}{s.name.clone()}<b>{current}</b>
                </button>
            }
        });
        items.collect_view()
    };
    let lines = Memo::new(move |_| shown.with(|names| Shown::new(panel.get(), names)));
    view! {
        <Lines lines grid hover selectable choose />
        {move || selectable.get().then(|| view! { <div class="legend">{legend}</div> })}
    }
}
