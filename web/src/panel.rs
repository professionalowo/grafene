use crate::{
    View,
    chart::{Chart, Sparkline, Table},
};
use gloo_net::http::Request;
use grafene_shared::{Board, Kind, Level, Panel, Rename, format::format};
use leptos::{ev, html, prelude::*, task::spawn_local};

fn class(level: Option<Level>) -> &'static str {
    match level {
        Some(Level::Good) => "Good",
        Some(Level::Warn) => "Warn",
        Some(Level::Critical) => "Critical",
        None => "",
    }
}

/// Symbol und Text, damit der Zustand nie nur an der Farbe haengt
fn badge(level: Option<Level>) -> impl IntoView {
    let (icon, text) = match level? {
        Level::Good => ("✓", "normal"),
        Level::Warn => ("!", "erhöht"),
        Level::Critical => ("✕", "kritisch"),
    };
    Some(
        view! { <span class=format!("level {}", class(level))><i aria-hidden="true">{icon}</i>{text}</span> },
    )
}

/// Ueberschrift mit Stift zum Umbenennen, gespeichert wird in dashboards.toml
#[component]
fn Title(
    board: RwSignal<Option<Board>>,
    row: usize,
    index: usize,
    refresh: Callback<()>,
    view: RwSignal<View>,
) -> impl IntoView {
    let title = Memo::new(move |_| {
        board
            .with(|b| Some(b.as_ref()?.rows.get(row)?.panels.get(index)?.title.clone()))
            .unwrap_or_default()
    });
    let editable = Memo::new(move |_| board.with(|b| b.as_ref().is_some_and(|b| b.editable)));
    // Beim Bearbeiten: der Name, mit dem angefangen wurde
    let editing = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let input = NodeRef::<html::Input>::new();
    Effect::new(move || {
        if let Some(input) = input.get() {
            let _ = input.focus();
            input.select();
        }
    });
    let close = move || {
        editing.set(None);
        error.set(None);
    };
    let save = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let (Some(old), Some(input)) = (editing.get_untracked(), input.get_untracked()) else {
            return;
        };
        let new = input.value().trim().to_owned();
        if busy.get_untracked() {
            return;
        }
        if new == old {
            return close();
        }
        let Some(uid) = board.with_untracked(|b| b.as_ref().map(|b| b.uid.clone())) else {
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let change = Rename {
                row,
                panel: index,
                old,
                new,
            };
            let result = match Request::put(&format!("/api/board/{uid}/title")).json(&change) {
                Ok(request) => request.send().await,
                Err(e) => Err(e),
            };
            // Waehrenddessen kann das Dashboard gewechselt worden sein
            if busy.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(r) if r.status() == 204 => {
                    board.update(|b| {
                        if let Some(p) = b
                            .as_mut()
                            .and_then(|b| b.rows.get_mut(row)?.panels.get_mut(index))
                        {
                            p.title = change.new;
                        }
                    });
                    close();
                    // Verwirft auch eine laufende Abfrage, die noch den alten Namen haette
                    refresh.run(());
                }
                Ok(r) if r.status() == 401 => view.set(View::Login),
                Ok(r) if r.status() == 409 => error.set(r.text().await.ok()),
                Ok(r) => error.set(Some(format!("Server antwortet mit Fehler {}", r.status()))),
                Err(_) => error.set(Some("Server nicht erreichbar".to_owned())),
            }
        });
    };
    move || {
        match editing.get() {
        Some(old) => view! {
            <form class="rename" on:submit=save
                on:keydown=move |e| if e.key() == "Escape" { close() }>
                <input node_ref=input value=old maxlength="100" required aria-label="Name des Panels" />
                <button disabled=move || busy.get() title="Speichern" aria-label="Speichern">"✓"</button>
                <button type="button" title="Abbrechen" aria-label="Abbrechen" on:click=move |_| close()>"✕"</button>
                {move || error.get().map(|e| view! { <div role="alert">{e}</div> })}
            </form>
        }
        .into_any(),
        None => view! {
            <h3>{title}</h3>
            {move || editable.get().then(|| view! {
                <button class="edit" title="Umbenennen" aria-label=move || format!("{} umbenennen", title.get())
                    on:click=move |_| editing.set(Some(title.get_untracked()))>"✎"</button>
            })}
        }
        .into_any(),
    }
    }
}

#[component]
pub fn PanelView(
    board: RwSignal<Option<Board>>,
    row: usize,
    index: usize,
    refresh: Callback<()>,
    view: RwSignal<View>,
) -> impl IntoView {
    let panel = Memo::new(move |_| {
        board
            .with(|b| Some(b.as_ref()?.rows.get(row)?.panels.get(index)?.clone()))
            .unwrap_or_default()
    });
    let grid = Memo::new(move |_| {
        board
            .with(|b| b.as_ref().map(|b| b.grid))
            .unwrap_or_default()
    });
    let head = panel.get_untracked();
    let hover = RwSignal::new(None::<usize>);
    let table = RwSignal::new(false);
    let is_chart = head.kind == Kind::Chart;

    view! {
        <article class=format!("panel {:?}", head.kind)
            style=format!("grid-column: span {}; min-height: {}px", head.w, u32::from(head.h) * 32)>
            <div class="head">
                <Title board row index refresh view />
                {(!head.desc.is_empty()).then(|| view! {
                    <span class="info" tabindex="0">"ⓘ"<span role="note">{head.desc}</span></span>
                })}
                {is_chart.then(|| view! {
                    <button class="toggle" on:click=move |_| table.update(|t| *t = !*t)>
                        {move || if table.get() { "Diagramm" } else { "Tabelle" }}
                    </button>
                })}
            </div>
            {move || {
                let p = panel.get();
                let empty = if p.kind == Kind::Chart {
                    p.data.series.iter().all(|s| s.points.iter().all(Option::is_none))
                } else {
                    p.data.now.is_empty()
                };
                if let Some(error) = p.data.error {
                    return view! { <div class="empty" role="alert">"Fehler: " {error}</div> }.into_any();
                }
                if empty {
                    return view! { <div class="empty">"Keine Daten"</div> }.into_any();
                }
                match p.kind {
                    Kind::Stat => stat(p).into_any(),
                    Kind::State => state(p).into_any(),
                    Kind::Gauge => gauge(p).into_any(),
                    Kind::Bars => bars(p).into_any(),
                    Kind::Chart if table.get() => view! { <Table panel=p grid=grid.get() /> }.into_any(),
                    Kind::Chart => view! { <Chart panel=p grid=grid.get() hover /> }.into_any(),
                }
            }}
        </article>
    }
}

fn stat(p: Panel) -> impl IntoView {
    let value = p.data.now[0].1;
    let trend = p.data.series.into_iter().next();
    let steps = Panel {
        steps: p.steps,
        ..Default::default()
    };
    view! {
        <div class="value">{format(value, p.unit, p.decimals)}</div>
        {badge(steps.level(value))}
        {trend.map(|series| view! { <Sparkline series /> })}
    }
}

fn state(p: Panel) -> impl IntoView {
    let look = |value: f64| {
        if value == 1.0 {
            ("Good", "✓", "OK")
        } else {
            ("Critical", "✕", "AUS")
        }
    };
    if let [(name, value)] = p.data.now.as_slice()
        && name.is_empty()
    {
        let (class, icon, text) = look(*value);
        return view! {
            <div class=format!("value level single {class}")><i aria-hidden="true">{icon}</i>{text}</div>
        }
        .into_any();
    }
    let items = p.data.now.into_iter().map(|(name, value)| {
        let (class, icon, text) = look(value);
        view! { <span class=format!("level {class}")><i aria-hidden="true">{icon}</i>{name}<b>{text}</b></span> }
    });
    view! { <div class="states">{items.collect_view()}</div> }.into_any()
}

fn gauge(p: Panel) -> impl IntoView {
    let value = p.data.now[0].1;
    let level = p.level(value);
    let (min, max) = (p.min.unwrap_or(0.0), p.max.unwrap_or(100.0));
    let share = ((value - min) / (max - min)).clamp(0.0, 1.0) * 100.0;
    let arc = "M10 60 A50 50 0 0 1 110 60";
    view! {
        <div class="gauge">
            <svg viewBox="0 0 120 66" aria-hidden="true">
                <path class="arc" d=arc />
                <path class=format!("arc {}", class(level)) d=arc pathLength="100"
                    stroke-dasharray=format!("{share:.1} 200") />
            </svg>
            <div class="value">{format(value, p.unit, p.decimals)}</div>
            {badge(level)}
        </div>
    }
}

fn bars(p: Panel) -> impl IntoView {
    let top = p.data.now.iter().map(|(_, v)| *v).fold(0.0, f64::max);
    let max = p.max.unwrap_or(top);
    let rows: Vec<_> = p.data.now.iter().map(|(name, value)| {
        let share = if max > 0.0 { (value / max).clamp(0.0, 1.0) * 100.0 } else { 0.0 };
        view! {
            <div class="name">{name.clone()}</div>
            <div class="bar"><div class=class(p.level(*value)) style=format!("width: {share:.2}%")></div></div>
            <div class="num">{format(*value, p.unit, p.decimals)}</div>
        }
    }).collect();
    view! { <div class="bars">{rows}</div> }
}
