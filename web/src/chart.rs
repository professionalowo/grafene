//! Diagramme: Achsen, Legende und Tooltip als HTML, die Kurven selbst zeichnet plot.rs.
use crate::plot::{Curve, Plot, Point, Position, hit};
use grafene_shared::{
    Color, Grid, Panel, Series, Size,
    format::{format, ticks},
};
use leptos::{ev, prelude::*};
use wasm_bindgen::JsCast;

/// So lange Luecken werden noch verbunden
const MAX_GAP: i64 = 240;

/// Zerlegt die Messpunkte an Luecken in zusammenhaengende Stuecke
fn runs(present: impl Iterator<Item = usize>, step: i64) -> Box<[Vec<usize>]> {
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
    out.into_boxed_slice()
}

fn x(i: usize, len: usize) -> f32 {
    i as f32 / (len.max(2) - 1) as f32
}

fn curves(series: &[Series], grid: Grid, stacked: bool, y: impl Fn(f64) -> f64) -> Box<[Curve]> {
    let any = |i: &usize| series.iter().any(|s| s.value(*i).is_some());
    let shared = stacked.then(|| runs((0..grid.len).filter(any), grid.step));
    let mut base = vec![0.0; grid.len];
    let fill = match (stacked, series.len()) {
        (true, _) => 0.35,
        (false, 1) => 0.1,
        _ => 0.0,
    };
    series
        .iter()
        .map(|s| {
            let value = |i: usize| s.value(i);
            let own = || runs((0..grid.len).filter(|i| value(*i).is_some()), grid.step);
            let point = |i: usize| Point {
                x: x(i, grid.len),
                y: y(base[i] + value(i).unwrap_or(0.0)) as f32,
                floor: if stacked { y(base[i]) as f32 } else { 1.0 },
            };
            let draw = |runs: &[Vec<usize>]| {
                let points = |run: &Vec<usize>| run.iter().map(|i| point(*i)).collect();
                runs.iter().map(points).collect()
            };
            let runs = match &shared {
                Some(shared) => draw(shared),
                None => draw(&own()),
            };
            if stacked {
                for (i, b) in base.iter_mut().enumerate() {
                    *b += value(i).unwrap_or(0.0);
                }
            }
            Curve {
                color: s.color,
                fill,
                runs,
            }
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
fn time_labels(grid: Grid) -> Box<[(f64, String)]> {
    let span = (grid.len as i64 - 1) * grid.step;
    if span <= 0 {
        return Box::default();
    }
    let every = [
        600, 900, 1800, 3600, 7200, 14400, 21600, 43200, 86400, 172_800, 432_000,
    ]
    .into_iter()
    .find(|e| span / e <= 6)
    .unwrap_or(864_000);
    let offset = -(date(grid.end()).get_timezone_offset() as i64) * 60;
    let first = (grid.start + offset + every - 1).div_euclid(every) * every - offset;
    (0..)
        .map(|i| first + i * every)
        .take_while(|t| *t <= grid.end())
        .map(|t| {
            let d = date(t);
            let text = if every >= 86400 { day(&d) } else { clock(&d) };
            ((t - grid.start) as f64 / span as f64 * 100.0, text)
        })
        // Am Rand wuerde der Text abgeschnitten
        .filter(|(p, _)| (3.0..=97.0).contains(p))
        .collect()
}

fn swatch(color: Color, area: bool) -> impl IntoView {
    view! { <i class=if area { "swatch area" } else { "swatch" } style=format!("background: {}", color.css())></i> }
}

/// Finger statt Maus? Klicks und Kontextmenues sind im Browser ebenfalls Zeigerereignisse
pub fn is_touch(event: &web_sys::MouseEvent) -> bool {
    event
        .dyn_ref::<web_sys::PointerEvent>()
        .is_some_and(|e| e.pointer_type() == "touch")
}

/// Diagramm mit Legende. `only` sind die Namen der gezeigten Kurven, leer zeigt alle
#[component]
pub fn Chart(
    panel: Panel,
    grid: Grid,
    hover: RwSignal<Option<usize>>,
    only: RwSignal<Vec<String>>,
) -> impl IntoView {
    let names: Vec<_> = panel.data.series.iter().map(|s| s.name.clone()).collect();
    let names = StoredValue::new(names);
    // Eine ausgewaehlte Kurve kann verschwinden, dann bliebe das Diagramm sonst leer
    let shown = Memo::new(move |_| {
        let mut shown = only.get();
        names.with_value(|names| shown.retain(|n| names.contains(n)));
        shown
    });
    let click = move |name: &String, several: bool| {
        let mut new = shown.get_untracked();
        if several {
            if new.is_empty() {
                new = names.get_value();
            }
            if new.contains(name) {
                new.retain(|n| n != name);
            } else {
                new.push(name.clone());
            }
            if names.with_value(|names| names.iter().all(|n| new.contains(n))) {
                new.clear();
            }
        } else if new.len() == 1 && new[0] == *name {
            new.clear();
        } else {
            new = vec![name.clone()];
        }
        only.set(new);
    };
    // Bei nur einer Kurve gibt es nichts auszuwaehlen
    let choose = (panel.data.series.len() > 1)
        .then(|| Callback::new(move |(name, several): (String, bool)| click(&name, several)));
    let legend = (panel.data.series.len() > 1).then(|| {
        let items = panel.data.series.iter().map(|s| {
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
                <button aria-pressed=move || active().to_string()
                    title="Nur diese Kurve zeigen, mit Strg mehrere wählen"
                    on:click=move |e| {
                        // Ohne Tastatur: der erste Tipp waehlt eine Kurve, weitere kommen dazu
                        let more = is_touch(&e) && shown.with_untracked(|s| !s.is_empty());
                        click(&name, more || e.ctrl_key() || e.meta_key() || e.shift_key());
                    }>
                    {swatch(s.color, panel.stacked)}{s.name.clone()}<b>{current}</b>
                </button>
            }
        });
        view! { <div class="legend">{items.collect_view()}</div> }
    });
    let lines = move || {
        let mut panel = panel.clone();
        shown.with(|shown| {
            if !shown.is_empty() {
                panel.data.series.retain(|s| shown.contains(&s.name));
            }
        });
        view! { <Lines panel grid hover choose /> }
    };
    view! {
        {lines}
        {legend}
    }
}

#[component]
fn Lines(
    panel: Panel,
    grid: Grid,
    hover: RwSignal<Option<usize>>,
    choose: Option<Callback<(String, bool)>>,
) -> impl IntoView {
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
        let values = series.iter().filter_map(|s| s.value(i));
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
    let mut curves = curves(&series, grid, stacked, |v| 1.0 - share(v));
    curves.reverse();
    let curves = StoredValue::new(curves);
    let names: Vec<_> = series.iter().rev().map(|s| s.name.clone()).collect();
    // Die Kurve unter der Maus, ein Klick waehlt sie aus wie in der Legende
    let near = RwSignal::new(None::<String>);
    let find = move |e: &web_sys::MouseEvent| {
        choose?;
        // Beim Tippen geht das Ablesen vor, dort waehlt man ueber die Legende
        if is_touch(e) {
            return None;
        }
        let plot = e.current_target()?.dyn_into::<web_sys::Element>().ok()?;
        let rect = plot.get_bounding_client_rect();
        let at = Position {
            x: (f64::from(e.client_x()) - rect.left()) as f32,
            y: (f64::from(e.client_y()) - rect.top()) as f32,
        };
        let size = Size {
            width: rect.width() as f32,
            height: rect.height() as f32,
        };
        let index = curves.with_value(|c| hit(c, at, size))?;
        names.get(index).cloned()
    };
    let find = StoredValue::new(find);
    let pick = move |e: ev::MouseEvent| {
        if let (Some(choose), Some(name)) = (choose, find.with_value(|find| find(&e))) {
            choose.run((name, e.ctrl_key() || e.meta_key() || e.shift_key()));
        }
    };

    let labels: Vec<_> = ticks
        .iter()
        .map(|t| (share(*t) * 100.0, format(*t, unit, None)))
        .collect();
    let widest = labels
        .iter()
        .map(|(_, text)| text)
        .max_by_key(|text| text.chars().count())
        .cloned();
    let point = move |e: ev::PointerEvent| {
        let found = find.with_value(|find| find(&e));
        if near.with_untracked(|near| *near != found) {
            near.set(found);
        }
        let Some(target) = e
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let rect = target.get_bounding_client_rect();
        let position = (f64::from(e.client_x()) - rect.left()) / rect.width().max(1.0);
        let index = Some((position.clamp(0.0, 1.0) * last as f64).round() as usize);
        // Auf demselben Messpunkt bleibt das Wertefeld stehen, statt neu zu entstehen
        if hover.get_untracked() != index {
            hover.set(index);
        }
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
            .filter_map(|s| Some((s.value(i)?, s.color, s.name.clone())))
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        let empty = rows.is_empty().then_some("keine Daten");
        let rows = rows
            .into_iter()
            .map(|(value, color, name)| {
                let marked = {
                    let name = name.clone();
                    move || near.with(|near| near.as_ref() == Some(&name))
                };
                view! {
                    <span class="key" class:near=marked>{swatch(color, false)}{name}</span>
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
        // Langes Druecken liest Werte ab und soll nicht das Menue des Panels oeffnen
        <div class="chart" on:contextmenu=move |e| if is_touch(&e) { e.prevent_default(); e.stop_propagation() }>
            <div class="yaxis">
                <div class="size">{widest}</div>
                {labels.iter().map(|(p, text)| view! { <span style=format!("bottom: {p:.2}%")>{text.clone()}</span> }).collect_view()}
            </div>
            <div class="plot" class:pick=move || near.with(Option::is_some) on:click=pick tabindex="0" role="img"
                aria-label=format!("{}, Pfeiltasten zeigen einzelne Werte", panel.title)
                on:pointermove=point on:pointerdown=point
                on:pointerleave=move |e| { near.set(None); if !is_touch(&e) { hover.set(None) } }
                on:pointercancel=move |_| hover.set(None) on:blur=move |_| hover.set(None) on:keydown=key>
                {labels.iter().map(|(p, _)| view! { <div class="gridline" style=format!("bottom: {p:.2}%")></div> }).collect_view()}
                <Plot curves line_width=2.0 />
                {time_labels(grid).into_iter().map(|(p, text)| view! {
                    <span class="xlabel" style=format!("left: {p:.2}%")>{text}</span>
                }).collect_view()}
                {tip}
            </div>
        </div>
    }
}

#[component]
pub fn Sparkline(series: Series) -> impl IntoView {
    let len = series.points.len();
    let values = || (0..len).filter_map(|i| series.value(i));
    let (lo, hi) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let y = |v: f64| {
        if hi > lo {
            0.93 - (v - lo) / (hi - lo) * 0.86
        } else {
            0.5
        }
    };
    // Luecken im kleinen Verlauf immer verbinden
    let run = (0..len).filter_map(|i| {
        Some(Point {
            x: x(i, len),
            y: y(series.value(i)?) as f32,
            floor: 1.0,
        })
    });
    let curves = StoredValue::new(Box::from([Curve {
        color: series.color,
        fill: 0.0,
        runs: Box::from([run.collect()]),
    }]));
    view! { <div class="spark"><Plot curves line_width=1.5 /></div> }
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
            let value = s.value(i);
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

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Grid = Grid {
        start: 0,
        step: 60,
        len: 3,
    };

    fn series<const N: usize>(points: [Option<f32>; N]) -> Series {
        Series {
            points: Box::from(points),
            ..Series::default()
        }
    }

    /// Hoehe und Unterkante aller Punkte, nach Stuecken getrennt
    fn heights(curve: &Curve) -> Vec<Vec<(f32, f32)>> {
        let run = |run: &[Point]| run.iter().map(|p| (p.y, p.floor)).collect();
        curve.runs.iter().map(|r| run(r)).collect()
    }

    #[test]
    fn luecken() {
        // 5 - 1 = 4 Minuten wird verbunden, 10 - 5 = 5 Minuten nicht
        assert_eq!(
            *runs([0, 1, 5, 10].into_iter(), 60),
            [vec![0, 1, 5], vec![10]]
        );
        // Bei grossem Abstand zaehlen nur direkte Nachbarn als verbunden
        assert_eq!(*runs([0, 1, 3].into_iter(), 3600), [vec![0, 1], vec![3]]);
        assert!(runs([].into_iter(), 60).is_empty());
    }

    #[test]
    fn waagrechte_stelle() {
        assert_eq!([0, 1, 2].map(|i| x(i, 3)), [0.0, 0.5, 1.0]);
        assert_eq!(x(0, 1), 0.0);
    }

    #[test]
    fn einzelne_kurven() {
        let all = [
            series([Some(1.0), Some(2.0), Some(3.0)]),
            series([None, Some(5.0), None]),
        ];
        let out = curves(&all, GRID, false, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 1.0), (2.0, 1.0), (3.0, 1.0)]]);
        assert_eq!(heights(&out[1]), [[(5.0, 1.0)]]);
        // Nur eine Kurve allein bekommt eine Flaeche
        assert_eq!(out[0].fill, 0.0);
        assert!(curves(&all[..1], GRID, false, |v| v)[0].fill > 0.0);
    }

    #[test]
    fn gestapelte_kurven() {
        let all = [
            series([Some(1.0), Some(2.0), None]),
            series([Some(10.0), None, None]),
        ];
        let out = curves(&all, GRID, true, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 0.0), (2.0, 0.0)]]);
        // Steht auf der ersten. Ein fehlender Wert zaehlt als 0, solange eine andere einen hat
        assert_eq!(heights(&out[1]), [[(11.0, 1.0), (2.0, 2.0)]]);
    }
}
