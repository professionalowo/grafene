mod rating;
mod values;

use crate::{
    chart::{Chart, Sparkline, Table},
    colors::ColorMenu,
    page::Page,
    title::{Heading, Title},
};
use grafene_shared::{Data, Kind, Panel, Target};
use leptos::{ev, html, prelude::*};
use rating::Note;
use std::sync::Arc;
use values::{skeleton, values};
use wasm_bindgen::JsCast;

#[derive(Clone, PartialEq)]
enum Content {
    Loading,
    Error(String),
    Empty,
    Chart,
    Table,
    Values,
}

impl Content {
    fn of(panel: &Panel, table: bool) -> Self {
        let (now, series) = match &panel.data {
            Data::Pending => return Self::Loading,
            Data::Failed(error) => return Self::Error(error.clone()),
            Data::Ready { now, series } => (now, series),
        };
        let chart = panel.kind == Kind::Chart;
        let empty = if chart {
            let mut points = series.iter().flat_map(|s| &s.points);
            points.all(Option::is_none)
        } else {
            now.is_empty()
        };
        match (empty, chart, table) {
            (true, ..) => Self::Empty,
            (_, true, true) => Self::Table,
            (_, true, false) => Self::Chart,
            (_, false, _) => Self::Values,
        }
    }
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
    let (is_chart, is_stat) = (head.kind == Kind::Chart, head.kind == Kind::Stat);
    let note = Memo::new(move |_| panel.with(|p| Note::of(p)));
    // Changes only when something else is shown, so new values keep the elements
    let content = Memo::new(move |_| panel.with(|p| Content::of(p, table.get())));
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
                {move || note.get().map(Note::view)}
                {is_chart.then(|| view! {
                    <button class="toggle" on:click=move |_| table.update(|t| *t = !*t)>
                        {move || if table.get() { "Diagramm" } else { "Tabelle" }}
                    </button>
                })}
            </div>
            {move || match content.get() {
                Content::Loading => panel.with_untracked(|p| skeleton(p)).into_any(),
                Content::Error(error) => view! { <div class="empty" role="alert">"Fehler: " {error}</div> }.into_any(),
                Content::Empty => view! { <div class="empty">"Keine Daten"</div> }.into_any(),
                Content::Chart => view! { <Chart panel grid hover only /> }.into_any(),
                Content::Table => (move || view! { <Table panel=panel.get() grid=grid.get() /> }).into_any(),
                Content::Values => view! {
                    {move || panel.with(|p| values(p))}
                    {is_stat.then(|| view! { <Sparkline panel grid /> })}
                }.into_any(),
            }}
        </article>
    }
}
