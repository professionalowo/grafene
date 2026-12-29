use crate::{
    chart::{Chart, Table, sparkline},
    colors::ColorMenu,
    title::{Heading, Page, Title},
};
use grafene_shared::{Kind, Level, Panel, Reading, Target, format::format};
use leptos::{ev, html, prelude::*};
use std::sync::Arc;
use wasm_bindgen::JsCast;

const fn class(level: Option<Level>) -> &'static str {
    match level {
        Some(Level::Good) => "Good",
        Some(Level::Warn) => "Warn",
        Some(Level::Critical) => "Critical",
        None => "",
    }
}

/// Icon and text, so the state never depends on color alone
fn mark(classes: &str, level: Level, text: impl IntoView) -> impl IntoView {
    let icon = match level {
        Level::Good => "✓",
        Level::Warn => "!",
        Level::Critical => "✕",
    };
    view! {
        <span class=format!("{classes} {}", class(Some(level)))><i aria-hidden="true">{icon}</i>{text}</span>
    }
}

fn badge(level: Option<Level>) -> impl IntoView {
    level.map(|level| {
        let text = match level {
            Level::Good => "normal",
            Level::Warn => "erhöht",
            Level::Critical => "kritisch",
        };
        mark("level", level, text)
    })
}

#[component]
pub fn PanelView(page: Page, row: usize, index: usize) -> impl IntoView {
    let board = page.board;
    let panel = Memo::new(move |_| {
        board
            .with(|b| Some(b.as_ref()?.rows.get(row)?.panels.get(index)?.clone()))
            .unwrap_or_default()
    });
    let title = Signal::derive(move || panel.with(|p| p.title.clone()));
    let saved = Callback::new(move |new: Arc<str>| {
        page.edit_rows(|rows| {
            if let Some(p) = rows.get_mut(row).and_then(|r| r.panels.get_mut(index)) {
                Arc::make_mut(p).title = Arc::clone(&new);
            }
        });
    });
    let grid = Memo::new(move |_| {
        board
            .with(|b| b.as_ref().map(|b| b.grid))
            .unwrap_or_default()
    });
    let head = panel.get_untracked();
    let hover = RwSignal::new(None::<usize>);
    let only = RwSignal::new(vec![]);
    let table = RwSignal::new(false);
    let is_chart = head.kind == Kind::Chart;
    let article = NodeRef::<html::Article>::new();
    if is_chart {
        // After a tap the values stay until the next tap elsewhere
        let outside = window_event_listener(ev::pointerdown, move |e| {
            let target = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            let plot = target.and_then(|t| t.closest(".plot").ok().flatten());
            let article = article.get_untracked();
            let inside = article.is_some_and(|a| a.contains(plot.as_deref()));
            if (plot.is_none() || !inside) && hover.get_untracked().is_some() {
                hover.set(None);
            }
        });
        on_cleanup(move || outside.remove());
    }

    view! {
        <article node_ref=article class=format!("panel {:?}", head.kind)
            style=format!("grid-column: span {}; min-height: {}px", head.size.width, u32::from(head.size.height) * 32)>
            <div class="head">
                <Title page uid=page.uid() target=Target::Panel { row, index } title saved heading=Heading::Panel />
                {matches!(head.kind, Kind::Chart | Kind::Stat).then(|| view! { <ColorMenu page row index panel /> })}
                {(!head.desc.is_empty()).then(|| view! {
                    <span class="info" tabindex="0">"ⓘ"<span role="note">{head.desc.clone()}</span></span>
                })}
                {is_chart.then(|| view! {
                    <button class="toggle" on:click=move |_| table.update(|t| *t = !*t)>
                        {move || if table.get() { "Diagramm" } else { "Tabelle" }}
                    </button>
                })}
            </div>
            {move || {
                let p = panel.get();
                if page.loading.get() {
                    return skeleton(&p).into_any();
                }
                let empty = if p.kind == Kind::Chart {
                    p.data.series.iter().all(|s| s.points.iter().all(Option::is_none))
                } else {
                    p.data.now.is_empty()
                };
                if let Some(error) = p.data.error.clone() {
                    return view! { <div class="empty" role="alert">"Fehler: " {error}</div> }.into_any();
                }
                if empty {
                    return view! { <div class="empty">"Keine Daten"</div> }.into_any();
                }
                match p.kind {
                    Kind::Stat => stat(&p).into_any(),
                    Kind::State => state(&p).into_any(),
                    Kind::Gauge => gauge(&p).into_any(),
                    Kind::Bars => bars(&p).into_any(),
                    Kind::Chart if table.get() => view! { <Table panel=p grid=grid.get() /> }.into_any(),
                    Kind::Chart => view! { <Chart panel=p grid=grid.get() hover only /> }.into_any(),
                }
            }}
        </article>
    }
}

/// Placeholder in the shape of the later content
fn skeleton(p: &Panel) -> impl IntoView + use<> {
    let blocks: &[&str] = match p.kind {
        Kind::Stat if p.steps.is_empty() => &["number", "area"],
        Kind::Stat => &["number", "badge", "area"],
        Kind::Gauge => &["ring"],
        Kind::Bars => &["line", "line", "line", "line", "line", "line"],
        Kind::Chart => &["area", "line"],
        Kind::State if p.size.width < 12 => &["number single"],
        Kind::State => &["tile"; 8],
    };
    let blocks = blocks
        .iter()
        .map(|block| view! { <div class=*block></div> })
        .collect_view();
    view! { <div class="skeleton" aria-hidden="true">{blocks}</div> }
}

fn stat(p: &Panel) -> impl IntoView + use<> {
    let value = p.data.now[0].value;
    view! {
        <div class="value">{format(value, p.unit, p.decimals)}</div>
        {badge(p.level(value))}
        {p.data.series.first().map(sparkline)}
    }
}

fn state(p: &Panel) -> impl IntoView + use<> {
    let look = |value: f64| {
        if value == 1.0 {
            (Level::Good, "OK")
        } else {
            (Level::Critical, "AUS")
        }
    };
    if let [Reading { name, value }] = &*p.data.now
        && name.is_empty()
    {
        let (level, text) = look(*value);
        return mark("value level single", level, text).into_any();
    }
    let items = p.data.now.iter().map(|Reading { name, value }| {
        let (level, text) = look(*value);
        mark("level", level, view! { {name.clone()}<b>{text}</b> })
    });
    view! { <div class="states">{items.collect_view()}</div> }.into_any()
}

fn gauge(p: &Panel) -> impl IntoView + use<> {
    let value = p.data.now[0].value;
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

fn bars(p: &Panel) -> impl IntoView + use<> {
    let top = p.data.now.iter().map(|r| r.value).fold(0.0, f64::max);
    let max = p.max.unwrap_or(top);
    let rows: Vec<_> = p.data.now.iter().map(|Reading { name, value }| {
        let share = if max > 0.0 { (value / max).clamp(0.0, 1.0) * 100.0 } else { 0.0 };
        view! {
            <div class="name">{name.clone()}</div>
            <div class="bar"><div class=class(p.level(*value)) style=format!("width: {share:.2}%")></div></div>
            <div class="num">{format(*value, p.unit, p.decimals)}</div>
        }
    }).collect();
    view! { <div class="bars">{rows}</div> }
}
