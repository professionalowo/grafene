//! Diagramme: Achsen, Legende und Tooltip als HTML, die Kurven selbst zeichnet plot.rs.
use crate::{
    axis::{Axis, clock, date, day, time_labels},
    plot::{Curve, Plot, Point, Position, hit},
};
use grafene_shared::{Color, Grid, Panel, Series, Size, format::format};
use leptos::{ev, prelude::*};
use std::sync::Arc;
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

fn curves(series: &[&Series], grid: Grid, stacked: bool, y: impl Fn(f64) -> f64) -> Box<[Curve]> {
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

/// Farbfeld vor einem Namen, als Strich oder als Flaeche
pub fn swatch(color: Color, area: bool) -> impl IntoView {
    view! { <i class=if area { "swatch area" } else { "swatch" } style=format!("background: {}", color.css())></i> }
}

/// Finger statt Maus? Klicks und Kontextmenues sind im Browser ebenfalls Zeigerereignisse
pub fn is_touch(event: &web_sys::MouseEvent) -> bool {
    event
        .dyn_ref::<web_sys::PointerEvent>()
        .is_some_and(|e| e.pointer_type() == "touch")
}

/// Neue Auswahl nach einem Klick auf `name`, leer zeigt alle. Mit `several` kommt die Kurve dazu
/// oder faellt weg, sonst bleibt nur sie
fn toggle(mut shown: Vec<String>, names: &[String], name: &str, several: bool) -> Vec<String> {
    if !several {
        return if shown == [name] {
            vec![]
        } else {
            vec![name.to_owned()]
        };
    }
    if shown.is_empty() {
        shown = names.to_vec();
    }
    if shown.iter().any(|n| n == name) {
        shown.retain(|n| n != name);
    } else {
        shown.push(name.to_owned());
    }
    if names.iter().all(|n| shown.contains(n)) {
        shown.clear();
    }
    shown
}

/// Wert einer Kurve im Wertefeld
struct Entry<'a> {
    value: f64,
    series: &'a Series,
}

/// Alle Werte an Punkt `i`, der groesste zuerst
fn entries<'a>(series: &[&'a Series], i: usize) -> Vec<Entry<'a>> {
    let entry = |series: &&'a Series| {
        let value = series.value(i)?;
        Some(Entry { value, series })
    };
    let mut entries: Vec<_> = series.iter().filter_map(entry).collect();
    entries.sort_by(|a, b| b.value.total_cmp(&a.value));
    entries
}

/// Stelle der Maus im angeklickten Element und dessen Groesse
struct Pointer {
    at: Position,
    size: Size,
}

impl Pointer {
    fn of(event: &web_sys::MouseEvent) -> Option<Self> {
        let element = event
            .current_target()?
            .dyn_into::<web_sys::Element>()
            .ok()?;
        let rect = element.get_bounding_client_rect();
        Some(Self {
            at: Position {
                x: (f64::from(event.client_x()) - rect.left()) as f32,
                y: (f64::from(event.client_y()) - rect.top()) as f32,
            },
            size: Size {
                width: rect.width() as f32,
                height: rect.height() as f32,
            },
        })
    }
}

/// Die gezeigten Kurven eines Panels, ohne sie zu kopieren
struct Shown {
    panel: Arc<Panel>,
    /// Plaetze in `panel.data.series`
    places: Box<[usize]>,
}

impl Shown {
    /// Leere `names` zeigen alle
    fn new(panel: Arc<Panel>, names: &[String]) -> Self {
        let all = panel.data.series.iter().enumerate();
        let places = all
            .filter(|(_, s)| names.is_empty() || names.contains(&s.name))
            .map(|(place, _)| place)
            .collect();
        Self { panel, places }
    }

    fn series(&self) -> Box<[&Series]> {
        let series = |place: &usize| &self.panel.data.series[*place];
        self.places.iter().map(series).collect()
    }
}

/// Diagramm mit Legende. `only` sind die Namen der gezeigten Kurven, leer zeigt alle
#[component]
pub fn Chart(
    panel: Arc<Panel>,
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
        let shown = shown.get_untracked();
        only.set(names.with_value(|names| toggle(shown, names, name, several)));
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
        let lines = shown.with(|names| Shown::new(panel.clone(), names));
        view! { <Lines lines grid hover choose /> }
    };
    view! {
        {lines}
        {legend}
    }
}

#[component]
fn Lines(
    lines: Shown,
    grid: Grid,
    hover: RwSignal<Option<usize>>,
    choose: Option<Callback<(String, bool)>>,
) -> impl IntoView {
    let Panel {
        title,
        unit,
        stacked,
        ..
    } = &*lines.panel;
    let (unit, stacked) = (*unit, *stacked);
    let label = format!("{title}, Pfeiltasten zeigen einzelne Werte");
    let series = lines.series();
    let axis = Axis::new(&lines.panel, &series, grid);
    let last = grid.len.saturating_sub(1);
    // Gezeichnet wird von oben nach unten: Liegt eine Kurve mit Wert 0 genau auf der
    // darunter, muss die untere sichtbar bleiben
    let mut curves = curves(&series, grid, stacked, |v| 1.0 - axis.share(v));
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
        let Pointer { at, size } = Pointer::of(e)?;
        let index = curves.with_value(|c| hit(c, at, size))?;
        names.get(index).cloned()
    };
    let find = StoredValue::new(find);
    let pick = move |e: ev::MouseEvent| {
        if let (Some(choose), Some(name)) = (choose, find.with_value(|find| find(&e))) {
            choose.run((name, e.ctrl_key() || e.meta_key() || e.shift_key()));
        }
    };

    let labels: Vec<_> = axis
        .ticks
        .iter()
        .map(|t| (axis.share(*t) * 100.0, format(*t, unit, None)))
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
        let Some(Pointer { at, size }) = Pointer::of(&e) else {
            return;
        };
        let share = (at.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let index = Some((share * last as f32).round() as usize);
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
        let rows = entries(&lines.series(), i);
        let empty = rows.is_empty().then_some("keine Daten");
        let rows = rows
            .into_iter()
            .map(|Entry { value, series }| {
                let name = series.name.clone();
                let marked = {
                    let name = name.clone();
                    move || near.with(|near| near.as_ref() == Some(&name))
                };
                view! {
                    <span class="key" class:near=marked>{swatch(series.color, false)}{name}</span>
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
        // Langes Druecken liest Werte ab und soll nicht das Menue des Browsers oeffnen
        <div class="chart" on:contextmenu=move |e| if is_touch(&e) { e.prevent_default() }>
            <div class="yaxis">
                <div class="size">{widest}</div>
                {labels.iter().map(|(p, text)| view! { <span style=format!("bottom: {p:.2}%")>{text.clone()}</span> }).collect_view()}
            </div>
            <div class="plot" class:pick=move || near.with(Option::is_some) on:click=pick tabindex="0" role="img"
                aria-label=label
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

/// Kleiner Verlauf ohne Achsen
pub fn sparkline(series: &Series) -> impl IntoView + use<> {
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
pub fn Table(panel: Arc<Panel>, grid: Grid) -> impl IntoView {
    let series = &panel.data.series;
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
        let out = curves(&all.each_ref(), GRID, false, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 1.0), (2.0, 1.0), (3.0, 1.0)]]);
        assert_eq!(heights(&out[1]), [[(5.0, 1.0)]]);
        // Nur eine Kurve allein bekommt eine Flaeche
        assert_eq!(out[0].fill, 0.0);
        assert!(curves(&[&all[0]], GRID, false, |v| v)[0].fill > 0.0);
    }

    #[test]
    fn gestapelte_kurven() {
        let all = [
            series([Some(1.0), Some(2.0), None]),
            series([Some(10.0), None, None]),
        ];
        let out = curves(&all.each_ref(), GRID, true, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 0.0), (2.0, 0.0)]]);
        // Steht auf der ersten. Ein fehlender Wert zaehlt als 0, solange eine andere einen hat
        assert_eq!(heights(&out[1]), [[(11.0, 1.0), (2.0, 2.0)]]);
    }
    #[test]
    fn auswahl() {
        let names = ["a", "b", "c"].map(str::to_owned);
        let click = |shown: &[&str], name, several| {
            let shown = shown.iter().map(|n| (*n).to_owned()).collect();
            toggle(shown, &names, name, several).join(" ")
        };
        assert_eq!(click(&[], "a", false), "a");
        assert_eq!(click(&["b", "c"], "a", false), "a");
        // Noch einmal auf dieselbe zeigt wieder alle
        assert_eq!(click(&["a"], "a", false), "");
        // Mit Strg dazu oder weg, alle zusammen gilt als keine Auswahl
        assert_eq!(click(&["a"], "b", true), "a b");
        assert_eq!(click(&[], "b", true), "a c");
        assert_eq!(click(&["a", "c"], "b", true), "");
    }

    #[test]
    fn gezeigte_kurven() {
        let named = |name: &str| Series {
            name: name.to_owned(),
            ..Series::default()
        };
        let mut panel = Panel::default();
        panel.data.series = vec![named("a"), named("b"), named("c")];
        let panel = Arc::new(panel);
        let shown = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|n| (*n).to_owned()).collect();
            let shown = Shown::new(panel.clone(), &names);
            let names: Vec<_> = shown.series().iter().map(|s| s.name.clone()).collect();
            names.join(" ")
        };
        assert_eq!(shown(&[]), "a b c");
        assert_eq!(shown(&["c", "a"]), "a c");
    }

    #[test]
    fn wertefeld() {
        let all = [series([Some(1.0)]), series([None]), series([Some(3.0)])];
        let values = |i| {
            entries(&all.each_ref(), i)
                .iter()
                .map(|e| e.value)
                .collect::<Vec<_>>()
        };
        assert_eq!(values(0), [3.0, 1.0]);
        assert!(values(1).is_empty());
    }
}
