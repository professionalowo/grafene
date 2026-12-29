//! Farbmenue eines Panels. Jede Auswahl wird sofort in dashboards.toml gespeichert.
use crate::{chart::swatch, title::Page};
use grafene_shared::{Color, Panel, Recolor};
use leptos::{prelude::*, task::spawn_local};
use std::sync::Arc;

#[component]
pub fn ColorMenu(page: Page, row: usize, index: usize, panel: Memo<Arc<Panel>>) -> impl IntoView {
    let editable = page.editable();
    let open = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let pick = move |query: usize, series: String, color: Option<Color>| {
        let uid = page.uid().get_untracked();
        let title = panel.with_untracked(|p| p.title.to_string());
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
            // Waehrenddessen kann das Dashboard gewechselt worden sein
            if error.try_set(result.err()).is_none() && error.get_untracked().is_none() {
                page.refresh.run(());
            }
        });
    };
    // Nur Namen und Farben, damit neue Messwerte das offene Menue nicht neu aufbauen
    let series = Memo::new(move |_| {
        panel.with(|p| {
            let all = p.data.series.iter();
            // "Uebrige" ist eine Summe und bleibt grau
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
                        "Verlauf".to_owned()
                    } else {
                        name.clone()
                    };
                    let auto = (!by_container).then(|| {
                        let name = name.clone();
                        view! {
                            <button class="auto" aria-pressed=(!fixed).to_string()
                                on:click=move |_| pick(query, name.clone(), None)>"Auto"</button>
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
                        aria-pressed=active.to_string()
                        style=format!("background: {}", color.css())
                        on:click=move |_| pick(query, name.clone(), Some(color))></button>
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
                {move || error.get().map(|e| view! { <p role="alert">{e}</p> })}
            </div>
        }
    };
    view! {
        {move || (editable.get() && series.with(|s| !s.is_empty())).then(|| view! {
            <span on:keydown=move |e| if e.key() == "Escape" { open.set(false) }>
                <button class="edit" title="Farben" aria-label="Farben ändern"
                    aria-expanded=move || open.get().to_string()
                    on:click=move |_| { error.set(None); open.update(|o| *o = !*o) }>"◑"</button>
                {move || open.get().then(menu)}
            </span>
        })}
    }
}
