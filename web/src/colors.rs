use crate::{
    chart::swatch,
    error::RequestError,
    flag,
    icons::{DROP, icon},
    title::Page,
};
use grafene_shared::{Color, ColorChoice, Panel, Recolor};
use leptos::{prelude::*, task::spawn_local};
use std::sync::Arc;

#[component]
pub fn ColorMenu(page: Page, row: usize, index: usize, panel: Memo<Arc<Panel>>) -> impl IntoView {
    let editable = page.editable();
    let open = RwSignal::new(false);
    let error = RwSignal::new(None::<RequestError>);
    let pick = move |query: usize, series: Arc<str>, color: ColorChoice| {
        let uid = page.uid().get_untracked();
        let title = panel.with_untracked(|p| p.title.clone());
        spawn_local(async move {
            let change = Recolor {
                row,
                index,
                title,
                query,
                series,
                color,
            };
            let result = page.save(&format!("/api/board/{uid}/color"), &change).await;
            // The dashboard may have been switched in the meantime
            if error.try_set(result.err()).is_none() && error.get_untracked().is_none() {
                page.refresh.run(());
            }
        });
    };
    // Only names and colors, so new values do not rebuild the open menu
    let series = Memo::new(move |_| {
        panel.with(|p| {
            let all = p.data.series().iter();
            // "Übrige" is a sum and stays gray
            all.filter(|s| !p.by_container || s.color != Color::Gray)
                .map(|s| (s.query, s.name.clone(), s.color, s.fixed))
                .collect::<Vec<_>>()
        })
    });
    let by_container = panel.with_untracked(|p| p.by_container);
    let menu = move || {
        let rows =
            series
                .get()
                .into_iter()
                .map(|(query, name, current, fixed)| {
                    let label = if name.is_empty() {
                        "Verlauf".into()
                    } else {
                        name.clone()
                    };
                    let auto = (!by_container).then(|| {
                        let name = name.clone();
                        view! {
                            <button class="auto" aria-pressed=flag(!fixed)
                                on:click=move |_| pick(query, name.clone(), ColorChoice::Auto)>"Auto"</button>
                        }
                    });
                    let colors = Color::ALL
                        .into_iter()
                        .filter(|(c, _)| !by_container || *c != Color::Gray);
                    let buttons = colors.map(|(color, text)| {
                let name = name.clone();
                let active = current == color && (fixed || by_container);
                view! {
                    <button class="color" title=text aria-label=format!("{label}: {text}")
                        aria-pressed=flag(active)
                        style:background=color.css()
                        on:click=move |_| pick(query, name.clone(), ColorChoice::Fixed(color))></button>
                }
            }).collect_view();
                    view! {
                        <div class="name">{swatch(current, true)}{label.clone()}</div>
                        <div class="choices">{buttons}{auto}</div>
                    }
                })
                .collect_view();
        view! {
            <div class="backdrop" on:click=move |_| open.set(false)></div>
            <div class="palette" role="dialog" aria-label="Farben">
                {rows}
                {by_container.then(|| view! {
                    <p>"Gilt in allen Container-Diagrammen. Ist die Farbe vergeben, wird getauscht."</p>
                })}
                {move || error.get().map(|e| view! { <p role="alert">{e.to_string()}</p> })}
            </div>
        }
    };
    view! {
        {move || (editable.get() && series.with(|s| !s.is_empty())).then(|| view! {
            <span on:keydown=move |e| if e.key() == "Escape" { open.set(false) }>
                <button class="edit" title="Farben" aria-label="Farben ändern"
                    aria-expanded=move || flag(open.get())
                    on:click=move |_| { error.set(None); open.update(|o| *o = !*o) }>{icon(DROP)}</button>
                {move || open.get().then(menu)}
            </span>
        })}
    }
}
