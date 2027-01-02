use super::{
    curves::curves,
    is_touch,
    selection::{Shown, USUAL_SERIES},
    swatch,
};
use crate::{
    axis::{Axis, clock, date, day, time_labels},
    plot::{Drawing, Plot, Position, hit},
};
use grafene_shared::{Grid, Series, Size, format::format};
use leptos::{ev, prelude::*};
use smallvec::SmallVec;
use std::sync::Arc;
use wasm_bindgen::JsCast;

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

#[component]
pub(super) fn Lines(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::curves::tests::series;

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
