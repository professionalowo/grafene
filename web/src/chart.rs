use crate::{
    axis::{Axis, clock, date, day, time_labels},
    flag,
    plot::{Curve, Drawing, Frame, Plot, Point, Position, hit},
};
use grafene_shared::{Color, Grid, Panel, Series, Size, format::format};
use itertools::Itertools;
use leptos::{ev, prelude::*};
use smallvec::{SmallVec, smallvec};
use std::{borrow::Cow, slice, sync::Arc};
use wasm_bindgen::JsCast;

/// In seconds
const MAX_GAP: i64 = 240;

fn runs(present: &[usize], step: i64) -> impl Iterator<Item = &[usize]> {
    present.chunk_by(move |a, b| b - a == 1 || (b - a) as i64 * step <= MAX_GAP)
}

fn x(i: usize, len: usize) -> f32 {
    i as f32 / (len.max(2) - 1) as f32
}

/// Indices at which at least one of the series has a value
fn present(series: &[&Series], len: usize) -> Box<[usize]> {
    let has_value = |i: &usize| series.iter().any(|s| s.value(*i).is_some());
    (0..len).filter(has_value).collect()
}

fn curves(series: &[&Series], grid: Grid, stacked: bool, y: impl Fn(f64) -> f64) -> Box<[Curve]> {
    let shared = stacked.then(|| present(series, grid.len));
    let mut base = stacked.then(|| vec![0.0; grid.len]);
    let fill = match (stacked, series.len()) {
        (true, _) => 0.35,
        (false, 1) => 0.1,
        _ => 0.0,
    };
    series
        .iter()
        .map(|s| {
            let value = |i: usize| s.value(i);
            let point = |i: usize| {
                let base = base.as_ref().map(|base| base[i]);
                Point {
                    x: x(i, grid.len),
                    y: y(base.unwrap_or(0.0) + value(i).unwrap_or(0.0)) as f32,
                    floor: base.map_or(1.0, |base| y(base) as f32),
                }
            };
            let draw = |present: &[usize]| {
                let points = |run: &[usize]| run.iter().map(|i| point(*i)).collect();
                runs(present, grid.step).map(points).collect()
            };
            let runs = match &shared {
                Some(shared) => draw(shared),
                None => draw(&present(slice::from_ref(s), grid.len)),
            };
            if let Some(base) = &mut base {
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

pub fn swatch(color: Color, area: bool) -> impl IntoView {
    view! { <i class=if area { "swatch area" } else { "swatch" } style:background=color.css()></i> }
}

/// Clicks and context menus are pointer events in browsers as well
pub fn is_touch(event: &web_sys::MouseEvent) -> bool {
    event
        .dyn_ref::<web_sys::PointerEvent>()
        .is_some_and(|e| e.pointer_type() == "touch")
}

/// An empty selection shows all. `several` adds or removes `name`, otherwise only `name` stays
fn toggle(
    mut shown: Vec<Arc<str>>,
    names: &[Arc<str>],
    name: Arc<str>,
    several: bool,
) -> Vec<Arc<str>> {
    if !several {
        return if matches!(&*shown, [only] if *only == name) {
            vec![]
        } else {
            vec![name]
        };
    }
    if shown.is_empty() {
        shown = names.to_vec();
    }
    if shown.contains(&name) {
        shown.retain(|n| *n != name);
    } else {
        shown.push(name);
    }
    if names.iter().all(|n| shown.contains(n)) {
        shown.clear();
    }
    shown
}

/// All containers and "Übrige"
const USUAL_SERIES: usize = 9;

struct Entry<'a> {
    value: f64,
    series: &'a Series,
}

fn entries<'a>(series: &[&'a Series], i: usize) -> SmallVec<[Entry<'a>; USUAL_SERIES]> {
    let entry = |series: &&'a Series| {
        let value = series.value(i)?;
        Some(Entry { value, series })
    };
    let mut entries: SmallVec<[Entry; USUAL_SERIES]> = series.iter().filter_map(entry).collect();
    entries.sort_by(|a, b| b.value.total_cmp(&a.value));
    entries
}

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

#[derive(PartialEq)]
struct Shown {
    panel: Arc<Panel>,
    /// Indices into the series of the panel
    places: Box<[usize]>,
}

impl Shown {
    fn new(panel: Arc<Panel>, names: &[Arc<str>]) -> Self {
        let all = panel.data.series().iter().enumerate();
        let places = all
            .filter(|(_, s)| names.is_empty() || names.contains(&s.name))
            .map(|(place, _)| place)
            .collect();
        Self { panel, places }
    }

    fn series(&self) -> SmallVec<[&Series; USUAL_SERIES]> {
        let series = |place: &usize| &self.panel.data.series()[*place];
        self.places.iter().map(series).collect()
    }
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

#[component]
fn Lines(
    lines: Memo<Shown>,
    grid: Memo<Grid>,
    hover: RwSignal<Option<usize>>,
    selectable: Memo<bool>,
    choose: Callback<(Arc<str>, bool)>,
) -> impl IntoView {
    let unit = move || lines.with(|l| l.panel.unit);
    let label = move || {
        let title = lines.with(|l| l.panel.title.clone());
        format!("{title}, Pfeiltasten zeigen einzelne Werte")
    };
    let axis = Memo::new(move |_| lines.with(|l| Axis::new(&l.panel, &l.series(), grid.get())));
    let drawing = Memo::new(move |_| {
        let grid = grid.get();
        let frame = axis.with(|axis| axis.frame(grid));
        let mut curves = lines.with(|l| curves(&l.series(), grid, l.panel.stacked, |v| frame.y(v)));
        // Drawn from top to bottom: if a series with value 0 covers the one below,
        // the lower one must stay visible
        curves.reverse();
        Arc::new(Drawing { curves, frame })
    });
    let last = move || grid.with(|g| g.len.saturating_sub(1));
    let near = RwSignal::new(None::<Arc<str>>);
    let find = move |e: &web_sys::MouseEvent| {
        // A tap reads values, selecting works through the legend
        if !selectable.get_untracked() || is_touch(e) {
            return None;
        }
        let Pointer { at, size } = Pointer::of(e)?;
        let index = drawing.with_untracked(|d| hit(&d.curves, at, size))?;
        lines.with_untracked(|l| Some(l.series().iter().rev().nth(index)?.name.clone()))
    };
    let pick = move |e: ev::MouseEvent| {
        if let Some(name) = find(&e) {
            choose.run((name, e.ctrl_key() || e.meta_key() || e.shift_key()));
        }
    };

    /// From the bottom in percent, and text
    type Labels = Vec<(f64, String)>;
    let labels = Memo::new(move |_| -> Labels {
        let frame = drawing.with(|d| d.frame);
        let label = |t: &f64| ((1.0 - frame.y(*t)) * 100.0, format(*t, unit(), None));
        axis.with(|axis| axis.ticks.iter().map(label).collect())
    });
    let widest = move || {
        labels.with(|labels| {
            let texts = labels.iter().map(|(_, text)| text);
            texts.max_by_key(|text| text.chars().count()).cloned()
        })
    };
    let scale = move || {
        let label = |(p, text)| view! { <span style=format!("bottom: {p:.2}%")>{text}</span> };
        labels.get().into_iter().map(label).collect_view()
    };
    let gridlines = move || {
        let line = |(p, _): &(f64, String)| view! { <div class="gridline" style=format!("bottom: {p:.2}%")></div> };
        labels.with(|labels| labels.iter().map(line).collect_view())
    };
    let times = move || {
        let label =
            |(p, text)| view! { <span class="xlabel" style=format!("left: {p:.2}%")>{text}</span> };
        time_labels(grid.get())
            .into_iter()
            .map(label)
            .collect_view()
    };
    let point = move |e: ev::PointerEvent| {
        let found = find(&e);
        if near.with_untracked(|near| *near != found) {
            near.set(found);
        }
        let Some(Pointer { at, size }) = Pointer::of(&e) else {
            return;
        };
        let share = (at.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let index = Some((share * last() as f32).round() as usize);
        if hover.get_untracked() != index {
            hover.set(index);
        }
    };
    let key = move |e: ev::KeyboardEvent| {
        let last = last();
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
        let (grid, last) = (grid.get(), last());
        let i = hover.get().filter(|i| *i <= last)?;
        let unit = unit();
        let left = i as f64 / last.max(1) as f64 * 100.0;
        let lines = lines.read();
        let series = lines.series();
        let rows = entries(&series, i);
        let empty = rows.is_empty().then_some("keine Daten");
        let rows = rows
            .into_iter()
            .map(|Entry { value, series }| {
                let name = series.name.clone();
                let marked = move || near.with(|near| near.as_ref() == Some(&name));
                view! {
                    <span class="key" class:near=marked>{swatch(series.color, false)}{series.name.clone()}</span>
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
        // A long press reads values and must not open the browser menu
        <div class="chart" on:contextmenu=move |e| if is_touch(&e) { e.prevent_default() }>
            <div class="yaxis">
                <div class="size">{widest}</div>
                {scale}
            </div>
            <div class="plot" class:pick=move || near.with(Option::is_some) on:click=pick tabindex="0" role="img"
                aria-label=label
                on:pointermove=point on:pointerdown=point
                on:pointerleave=move |e| { near.set(None); if !is_touch(&e) { hover.set(None) } }
                on:pointercancel=move |_| hover.set(None) on:blur=move |_| hover.set(None) on:keydown=key>
                {gridlines}
                <Plot drawing line_width=2.0 />
                {times}
                {tip}
            </div>
        </div>
    }
}

/// Leaves room above and below, so the line does not touch its neighbours
fn spark_drawing(series: &Series, grid: Grid) -> Drawing {
    let values = (0..grid.len).filter_map(|i| series.value(i));
    let (lo, hi) = values.minmax().into_option().unwrap_or_default();
    let margin = if hi > lo {
        (hi - lo) * 0.07 / 0.86
    } else {
        1.0
    };
    let frame = Frame::new(grid, (lo - margin, hi + margin));
    let run = (0..grid.len).filter_map(|i| {
        Some(Point {
            x: x(i, grid.len),
            y: frame.y(series.value(i)?) as f32,
            floor: 1.0,
        })
    });
    let curve = Curve {
        color: series.color,
        fill: 0.0,
        runs: smallvec![run.collect()],
    };
    Drawing {
        curves: Box::from([curve]),
        frame,
    }
}

/// The first series of the panel, if it has one
#[component]
pub fn Sparkline(panel: Memo<Arc<Panel>>, grid: Memo<Grid>) -> impl IntoView {
    let present = Memo::new(move |_| panel.with(|p| !p.data.series().is_empty()));
    let drawing = Memo::new(move |_| {
        let empty = Series::default();
        let draw = |p: &Arc<Panel>| {
            let series = p.data.series().first().unwrap_or(&empty);
            spark_drawing(series, grid.get())
        };
        Arc::new(panel.with(draw))
    });
    move || {
        present
            .get()
            .then(|| view! { <div class="spark"><Plot drawing line_width=1.5 /></div> })
    }
}

#[component]
pub fn Table(panel: Arc<Panel>, grid: Grid) -> impl IntoView {
    let series = panel.data.series();
    let head = series
        .iter()
        .map(|s| view! { <th scope="col">{s.name.clone()}</th> })
        .collect_view();
    let rows = (0..grid.len).rev().map(|i| {
        let d = date(grid.start + i as i64 * grid.step);
        let cells = series.iter().map(|s| {
            let value = s.value(i);
            view! { <td>{value.map_or(Cow::Borrowed("–"), |v| format(v, panel.unit, None).into())}</td> }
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
    use grafene_shared::{Data, Finite};

    const GRID: Grid = Grid {
        start: 0,
        step: 60,
        len: 3,
    };

    fn series<const N: usize>(points: [Option<f32>; N]) -> Series {
        Series {
            points: Box::from(points.map(|p| p.and_then(Finite::new))),
            ..Series::default()
        }
    }

    fn heights(curve: &Curve) -> Vec<Vec<(f32, f32)>> {
        let run = |run: &[Point]| run.iter().map(|p| (p.y, p.floor)).collect();
        curve.runs.iter().map(|r| run(r)).collect()
    }

    #[test]
    fn gaps() {
        assert!(runs(&[0, 1, 5, 10], 60).eq([&[0, 1, 5][..], &[10]]));
        assert!(runs(&[0, 1, 3], 3600).eq([&[0, 1][..], &[3]]));
        assert_eq!(runs(&[], 60).count(), 0);
    }

    #[test]
    fn horizontal_position() {
        assert_eq!([0, 1, 2].map(|i| x(i, 3)), [0.0, 0.5, 1.0]);
        assert_eq!(x(0, 1), 0.0);
    }

    #[test]
    fn single_curves() {
        let all = [
            series([Some(1.0), Some(2.0), Some(3.0)]),
            series([None, Some(5.0), None]),
        ];
        let out = curves(&all.each_ref(), GRID, false, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 1.0), (2.0, 1.0), (3.0, 1.0)]]);
        assert_eq!(heights(&out[1]), [[(5.0, 1.0)]]);
        assert_eq!(out[0].fill, 0.0);
        assert!(curves(&[&all[0]], GRID, false, |v| v)[0].fill > 0.0);
    }

    #[test]
    fn stacked_curves() {
        let all = [
            series([Some(1.0), Some(2.0), None]),
            series([Some(10.0), None, None]),
        ];
        let out = curves(&all.each_ref(), GRID, true, |v| v);
        assert_eq!(heights(&out[0]), [[(1.0, 0.0), (2.0, 0.0)]]);
        // A missing value counts as 0 as long as another series has one
        assert_eq!(heights(&out[1]), [[(11.0, 1.0), (2.0, 2.0)]]);
    }
    #[test]
    fn selection() {
        let names = ["a", "b", "c"].map(Arc::from);
        let click = |shown: &[&str], name: &str, several| {
            let shown = shown.iter().map(|n| (*n).into()).collect();
            toggle(shown, &names, name.into(), several).join(" ")
        };
        assert_eq!(click(&[], "a", false), "a");
        assert_eq!(click(&["b", "c"], "a", false), "a");
        assert_eq!(click(&["a"], "a", false), "");
        assert_eq!(click(&["a"], "b", true), "a b");
        assert_eq!(click(&[], "b", true), "a c");
        assert_eq!(click(&["a", "c"], "b", true), "");
    }

    #[test]
    fn shown_series() {
        let named = |name: &str| Series {
            name: name.into(),
            ..Series::default()
        };
        let panel = Arc::new(Panel {
            data: Data::Ready {
                now: Box::default(),
                series: vec![named("a"), named("b"), named("c")],
            },
            ..Panel::default()
        });
        let shown = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|n| (*n).into()).collect();
            let shown = Shown::new(panel.clone(), &names);
            let names: Vec<_> = shown.series().iter().map(|s| s.name.clone()).collect();
            names.join(" ")
        };
        assert_eq!(shown(&[]), "a b c");
        assert_eq!(shown(&["c", "a"]), "a c");
    }

    #[test]
    fn sparkline_margins() {
        let drawn = |points| {
            let drawing = spark_drawing(&series(points), GRID);
            let run = drawing.curves[0].runs[0].iter();
            run.map(|p| (p.y * 100.0).round()).collect::<Vec<_>>()
        };
        assert_eq!(drawn([Some(1.0), Some(3.0), Some(2.0)]), [93.0, 7.0, 50.0]);
        assert_eq!(drawn([Some(4.0), None, Some(4.0)]), [50.0, 50.0]);
    }

    #[test]
    fn tooltip_entries() {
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
