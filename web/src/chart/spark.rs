use super::curves::x;
use crate::plot::{Curve, Drawing, Frame, Plot, Point};
use grafene_shared::{Grid, Panel, Series};
use itertools::Itertools;
use leptos::prelude::*;
use smallvec::smallvec;
use std::sync::Arc;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::curves::tests::{GRID, series};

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
}
