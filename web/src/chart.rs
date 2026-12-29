//! Liniendiagramme als SVG. Die Zeichenflaeche ist 1000 x 1000 gross und wird gestreckt,
//! Beschriftungen liegen als HTML darueber und bleiben dadurch unverzerrt.
use grafene_shared::{
    Grid, Panel, Series,
    format::{format, ticks},
};
use leptos::{ev, prelude::*};
use std::fmt::Write;
use wasm_bindgen::JsCast;

const SIZE: f64 = 1000.0;
/// So lange Luecken werden noch verbunden
const MAX_GAP: i64 = 240;

/// Zerlegt die Messpunkte an Luecken in zusammenhaengende Stuecke
fn runs(present: impl Iterator<Item = usize>, step: i64) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![];
    for i in present {
        match out.last_mut() {
            Some(run)
                if run
                    .last()
                    .is_some_and(|l| i - l == 1 || (i - l) as i64 * step <= MAX_GAP) =>
            {
                run.push(i)
            }
            _ => out.push(vec![i]),
        }
    }
    out
}

fn line(points: impl Iterator<Item = (f64, f64)>) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.enumerate() {
        let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { "L" });
    }
    d
}

fn x(i: usize, len: usize) -> f64 {
    i as f64 / (len.max(2) - 1) as f64 * SIZE
}

/// Je Kurve: Farbe, Linie, Flaeche
fn paths(
    series: &[Series],
    grid: Grid,
    stacked: bool,
    y: impl Fn(f64) -> f64,
) -> Vec<(u8, String, String)> {
    let any = |i: &usize| {
        series
            .iter()
            .any(|s| s.points.get(*i).copied().flatten().is_some())
    };
    let shared = stacked.then(|| runs((0..grid.len).filter(any), grid.step));
    let mut base = vec![0.0; grid.len];
    series
        .iter()
        .map(|s| {
            let value = |i: usize| s.points.get(i).copied().flatten();
            let own;
            let runs = match &shared {
                Some(r) => r,
                None => {
                    own = runs((0..grid.len).filter(|i| value(*i).is_some()), grid.step);
                    &own
                }
            };
            let (mut stroke, mut area) = (String::new(), String::new());
            for run in runs {
                let top = |i: usize| y(base[i] + value(i).unwrap_or(0.0));
                let upper = line(run.iter().map(|&i| (x(i, grid.len), top(i))));
                stroke.push_str(&upper);
                if run.len() == 1 {
                    // Einzelner Messwert: Strich der Laenge 0 ergibt einen Punkt
                    stroke.push_str("h0");
                } else if stacked || series.len() == 1 {
                    let floor = |i: usize| if stacked { y(base[i]) } else { SIZE };
                    let lower = line(run.iter().rev().map(|&i| (x(i, grid.len), floor(i))));
                    let _ = write!(area, "{upper}L{}Z", &lower[1..]);
                }
            }
            if stacked {
                for (i, b) in base.iter_mut().enumerate() {
                    *b += value(i).unwrap_or(0.0);
                }
            }
            (s.color, stroke, area)
        })
        .collect()
}

fn date(time: i64) -> js_sys::Date {
    js_sys::Date::new(&(time as f64 * 1000.0).into())
}
fn clock(d: &js_sys::Date) -> String {
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}
fn day(d: &js_sys::Date) -> String {
    format!("{:02}.{:02}.", d.get_date(), d.get_month() + 1)
}

/// Achsenbeschriftung an runden Ortszeiten: Position in Prozent und Text
fn time_labels(grid: Grid) -> Vec<(f64, String)> {
    let span = (grid.len as i64 - 1) * grid.step;
    if span <= 0 {
        return vec![];
    }
    let every = [
        600, 900, 1800, 3600, 7200, 14400, 21600, 43200, 86400, 172_800, 432_000,
    ]
    .into_iter()
    .find(|e| span / e <= 6)
    .unwrap_or(864_000);
    let offset = -(date(grid.start + span).get_timezone_offset() as i64) * 60;
    let first = (grid.start + offset + every - 1).div_euclid(every) * every - offset;
    (0..)
        .map(|i| first + i * every)
        .take_while(|t| *t <= grid.start + span)
        .map(|t| {
            let d = date(t);
            let text = if every >= 86400 { day(&d) } else { clock(&d) };
            ((t - grid.start) as f64 / span as f64 * 100.0, text)
        })
        // Am Rand wuerde der Text abgeschnitten
        .filter(|(p, _)| (3.0..=97.0).contains(p))
        .collect()
}

fn swatch(color: u8, area: bool) -> impl IntoView {
    view! { <i class=if area { "swatch area" } else { "swatch" } style=format!("background: var(--c{color})")></i> }
}

#[component]
pub fn Chart(panel: Panel, grid: Grid, hover: RwSignal<Option<usize>>) -> impl IntoView {
    let Panel {
        unit,
        stacked,
        min,
        max,
        ..
    } = panel;
    let series = panel.data.series;
    let last = grid.len.saturating_sub(1);

    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..grid.len {
        let values = series
            .iter()
            .filter_map(|s| s.points.get(i).copied().flatten());
        if stacked {
            hi = hi.max(values.sum());
            lo = lo.min(0.0);
        } else {
            for v in values {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    let ticks = ticks((lo, hi), min, max, unit);
    let (bottom, top) = (ticks[0], ticks[ticks.len() - 1]);
    let share = move |v: f64| (v - bottom) / (top - bottom);
    // Gezeichnet wird von oben nach unten: Liegt eine Kurve mit Wert 0 genau auf der
    // darunter, muss die untere sichtbar bleiben
    let paths = paths(&series, grid, stacked, |v| (1.0 - share(v)) * SIZE);

    let labels: Vec<_> = ticks
        .iter()
        .map(|t| (share(*t) * 100.0, format(*t, unit, None)))
        .collect();
    let widest = labels
        .iter()
        .map(|l| l.1.clone())
        .max_by_key(|l| l.chars().count());
    let legend = (series.len() > 1).then(|| {
        let items = series.iter().map(|s| {
            let current = s
                .points
                .iter()
                .rev()
                .find_map(|p| *p)
                .map(|v| format(v, unit, None));
            view! { <span>{swatch(s.color, stacked)}{s.name.clone()}<b>{current}</b></span> }
        });
        view! { <div class="legend">{items.collect_view()}</div> }
    });

    let point = move |e: ev::PointerEvent| {
        let Some(target) = e
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let rect = target.get_bounding_client_rect();
        let position = (f64::from(e.client_x()) - rect.left()) / rect.width().max(1.0);
        hover.set(Some(
            (position.clamp(0.0, 1.0) * last as f64).round() as usize
        ));
    };
    let key = move |e: ev::KeyboardEvent| {
        let now = hover.get_untracked().unwrap_or(last);
        let next = match e.key().as_str() {
            "ArrowLeft" => Some(now.saturating_sub(1)),
            "ArrowRight" => Some((now + 1).min(last)),
            "Escape" => None,
            _ => return,
        };
        e.prevent_default();
        hover.set(next);
    };
    let tip = move || {
        let i = hover.get().filter(|i| *i <= last)?;
        let left = i as f64 / last.max(1) as f64 * 100.0;
        let mut rows: Vec<_> = series
            .iter()
            .filter_map(|s| Some((s.points.get(i).copied().flatten()?, s.color, s.name.clone())))
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        let empty = rows.is_empty().then_some("keine Daten");
        let rows = rows
            .into_iter()
            .map(|(value, color, name)| {
                view! {
                    <span class="key">{swatch(color, false)}{name}</span>
                    <b>{format(value, unit, None)}</b>
                }
            })
            .collect_view();
        let d = date(grid.start + i as i64 * grid.step);
        let side = if left > 50.0 {
            format!("right: calc({:.2}% + 10px)", 100.0 - left)
        } else {
            format!("left: calc({left:.2}% + 10px)")
        };
        Some(view! {
            <div class="cross" style=format!("left: {left:.2}%")></div>
            <div class="tip" style=side>
                <span class="time">{day(&d)} " " {clock(&d)} " " {empty}</span>
                {rows}
            </div>
        })
    };

    view! {
        <div class="chart">
            <div class="yaxis">
                <div class="size">{widest}</div>
                {labels.iter().map(|(p, text)| view! { <span style=format!("bottom: {p:.2}%")>{text.clone()}</span> }).collect_view()}
            </div>
            <div class="plot" tabindex="0" role="img"
                aria-label=format!("{}, Pfeiltasten zeigen einzelne Werte", panel.title)
                on:pointermove=point on:pointerdown=point
                on:pointerleave=move |_| hover.set(None) on:blur=move |_| hover.set(None) on:keydown=key>
                {labels.iter().map(|(p, _)| view! { <div class="gridline" style=format!("bottom: {p:.2}%")></div> }).collect_view()}
                <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">
                    {paths.into_iter().rev().map(|(color, stroke, area)| view! {
                        <path d=area fill=format!("var(--c{color})") fill-opacity=if stacked { "0.35" } else { "0.1" } />
                        <path d=stroke fill="none" stroke=format!("var(--c{color})") stroke-width="2" />
                    }).collect_view()}
                </svg>
                {time_labels(grid).into_iter().map(|(p, text)| view! {
                    <span class="xlabel" style=format!("left: {p:.2}%")>{text}</span>
                }).collect_view()}
                {tip}
            </div>
        </div>
        {legend}
    }
}

#[component]
pub fn Sparkline(series: Series) -> impl IntoView {
    let Series { color, points, .. } = series;
    let values = || points.iter().copied().flatten();
    let (lo, hi) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let y = |v: f64| {
        if hi > lo {
            930.0 - (v - lo) / (hi - lo) * 860.0
        } else {
            SIZE / 2.0
        }
    };
    let present = (0..points.len()).filter(|i| points[*i].is_some());
    // step 0: Luecken im kleinen Verlauf immer verbinden
    let d: String = runs(present, 0)
        .iter()
        .map(|run| {
            line(
                run.iter()
                    .filter_map(|&i| Some((x(i, points.len()), y(points[i]?)))),
            )
        })
        .collect();
    view! {
        <svg class="spark" viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">
            <path d=d fill="none" stroke=format!("var(--c{color})") stroke-width="1.5" vector-effect="non-scaling-stroke" />
        </svg>
    }
}

/// Dieselben Werte als Tabelle, neueste zuerst
#[component]
pub fn Table(panel: Panel, grid: Grid) -> impl IntoView {
    let series = panel.data.series;
    let head = series
        .iter()
        .map(|s| view! { <th scope="col">{s.name.clone()}</th> })
        .collect_view();
    let rows = (0..grid.len).rev().map(|i| {
        let d = date(grid.start + i as i64 * grid.step);
        let cells = series.iter().map(|s| {
            let value = s.points.get(i).copied().flatten();
            view! { <td>{value.map_or("–".to_owned(), |v| format(v, panel.unit, None))}</td> }
        });
        view! { <tr><td>{day(&d)} " " {clock(&d)}</td>{cells.collect_view()}</tr> }
    });
    view! {
        <div class="table" tabindex="0">
            <table><thead><tr><th scope="col">"Zeit"</th>{head}</tr></thead><tbody>{rows.collect_view()}</tbody></table>
        </div>
    }
}
