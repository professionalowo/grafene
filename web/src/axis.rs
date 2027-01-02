use crate::plot::Frame;
use grafene_shared::{Grid, Panel, Series, format::ticks};
use itertools::Itertools;

#[derive(PartialEq)]
pub struct Axis {
    pub ticks: Box<[f64]>,
}

impl Axis {
    pub fn new(panel: &Panel, series: &[&Series], grid: Grid) -> Self {
        let bounds = bounds(series, grid, panel.stacked);
        Self {
            ticks: ticks(bounds, panel.min, panel.max, panel.unit),
        }
    }

    pub fn frame(&self, grid: Grid) -> Frame {
        Frame::new(grid, (self.ticks[0], self.ticks[self.ticks.len() - 1]))
    }
}

fn bounds(series: &[&Series], grid: Grid, stacked: bool) -> (f64, f64) {
    if stacked {
        let sum = |i| series.iter().filter_map(|s| s.value(i)).sum();
        return (0.0, (0..grid.len).map(sum).fold(0.0, f64::max));
    }
    let values = series
        .iter()
        .flat_map(|s| (0..grid.len).filter_map(|i| s.value(i)));
    values.minmax().into_option().unwrap_or_default()
}

pub fn date(time: i64) -> js_sys::Date {
    js_sys::Date::new(&(time as f64 * 1000.0).into())
}
pub fn clock(d: &js_sys::Date) -> String {
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}
pub fn day(d: &js_sys::Date) -> String {
    format!("{:02}.{:02}.", d.get_date(), d.get_month() + 1)
}

struct Times {
    /// In seconds
    every: i64,
    times: Box<[i64]>,
}

impl Times {
    /// `offset` is local time minus UTC in seconds
    fn new(grid: Grid, offset: i64) -> Self {
        let span = grid.end() - grid.start;
        let every = [
            600, 900, 1800, 3600, 7200, 14400, 21600, 43200, 86400, 172_800, 432_000,
        ]
        .into_iter()
        .find(|e| span / e <= 6)
        .unwrap_or(864_000);
        let first = (grid.start + offset + every - 1).div_euclid(every) * every - offset;
        let times = (0..).map(|i| first + i * every);
        Self {
            every,
            times: times.take_while(|t| *t <= grid.end()).collect(),
        }
    }
}

/// Position in percent and text
pub fn time_labels(grid: Grid) -> Box<[(f64, String)]> {
    let span = grid.end() - grid.start;
    if span <= 0 {
        return Box::default();
    }
    let offset = -(date(grid.end()).get_timezone_offset() as i64) * 60;
    let Times { every, times } = Times::new(grid, offset);
    let label = |t: i64| {
        let d = date(t);
        let text = if every >= 86400 { day(&d) } else { clock(&d) };
        ((t - grid.start) as f64 / span as f64 * 100.0, text)
    };
    times
        .into_iter()
        .map(label)
        // Text at the edge would be cut off
        .filter(|(p, _)| (3.0..=97.0).contains(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::{Data, Finite, RANGES};

    const GRID: Grid = Grid {
        start: 0,
        step: 60,
        len: 2,
    };

    fn panel(stacked: bool, points: [[Option<f32>; 2]; 2]) -> Panel {
        let series = points.map(|points| Series {
            points: Box::from(points.map(|p| p.and_then(Finite::new))),
            ..Series::default()
        });
        Panel {
            stacked,
            data: Data::Ready {
                now: Box::default(),
                series: Vec::from(series),
            },
            ..Panel::default()
        }
    }

    fn all(panel: &Panel) -> Vec<&Series> {
        panel.data.series().iter().collect()
    }

    #[test]
    fn value_bounds() {
        let points = [[Some(1.0), Some(4.0)], [Some(2.0), None]];
        let limits = |stacked| {
            let panel = panel(stacked, points);
            bounds(&all(&panel), GRID, stacked)
        };
        assert_eq!(limits(false), (1.0, 4.0));
        assert_eq!(limits(true), (0.0, 4.0));
        let empty = panel(false, [[None; 2]; 2]);
        let empty = Axis::new(&empty, &all(&empty), GRID);
        assert!(empty.ticks.len() > 1 && empty.ticks.iter().all(|t| t.is_finite()));
    }

    #[test]
    fn frame_spans_all_ticks() {
        let panel = panel(true, [[Some(60.0), None], [Some(40.0), None]]);
        let axis = Axis::new(&panel, &all(&panel), GRID);
        assert_eq!(*axis.ticks, [0.0, 25.0, 50.0, 75.0, 100.0]);
        assert_eq!(axis.frame(GRID), Frame::new(GRID, (0.0, 100.0)));
    }

    #[test]
    fn clock_times() {
        // Starts at 00:20 local time, one hour ahead of UTC
        let grid = Grid {
            start: 1200 - 3600,
            step: 60,
            len: 361,
        };
        let Times { every, times } = Times::new(grid, 3600);
        assert_eq!(every, 3600);
        assert_eq!(*times, [0, 3600, 7200, 10800, 14400, 18000]);
        for (seconds, _) in RANGES {
            let len = seconds as usize / 60 + 1;
            let count = Times::new(Grid { len, ..grid }, 3600).times.len();
            assert!((3..=7).contains(&count), "{seconds}: {count}");
        }
    }
}
