use super::rating::{badge, class, mark};
use grafene_shared::{Kind, Panel, Reading, format::format};
use leptos::prelude::*;

/// Placeholder in the shape of the later content
pub(super) fn skeleton(p: &Panel) -> impl IntoView + use<> {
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

pub(super) fn values(p: &Panel) -> AnyView {
    let first = p.data.now().first().map(|r| r.value);
    match (p.kind, first) {
        (Kind::Stat, Some(value)) => stat(p, value).into_any(),
        (Kind::Gauge, Some(value)) => gauge(p, value).into_any(),
        (Kind::State, _) => state(p).into_any(),
        (Kind::Bars, _) => bars(p).into_any(),
        _ => ().into_any(),
    }
}

fn stat(p: &Panel, value: f64) -> impl IntoView + use<> {
    view! {
        <div class="value">{format(value, p.unit, p.decimals)}</div>
        {badge(p.level(value))}
    }
}

fn state(p: &Panel) -> impl IntoView + use<> {
    if let [Reading { name, value }] = p.data.now()
        && name.is_empty()
    {
        let (level, text) = p.state(*value);
        return mark("value level single", level, text.to_owned()).into_any();
    }
    let items = p.data.now().iter().map(|Reading { name, value }| {
        let (level, text) = p.state(*value);
        mark(
            "level",
            level,
            view! { {name.clone()}<b>{text.to_owned()}</b> },
        )
    });
    view! { <div class="states">{items.collect_view()}</div> }.into_any()
}

fn gauge(p: &Panel, value: f64) -> impl IntoView + use<> {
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
    let top = p.data.now().iter().map(|r| r.value).fold(0.0, f64::max);
    let max = p.max.unwrap_or(top);
    let rows: Vec<_> = p.data.now().iter().map(|Reading { name, value }| {
        let share = if max > 0.0 { (value / max).clamp(0.0, 1.0) * 100.0 } else { 0.0 };
        view! {
            <div class="name">{name.clone()}</div>
            <div class="bar"><div class=class(p.level(*value)) style=format!("width: {share:.2}%")></div></div>
            <div class="num">{format(*value, p.unit, p.decimals)}</div>
        }
    }).collect();
    view! { <div class="bars">{rows}</div> }
}
