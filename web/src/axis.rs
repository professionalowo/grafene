//! Achsen eines Diagramms: Wertebereich, runde Beschriftungen und Uhrzeiten.
use grafene_shared::{Grid, Panel, Series, format::ticks};

/// Senkrechte Achse mit runden Werten, der erste ist unten und der letzte oben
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

    /// Hoehe eines Werts: 0 ist unten, 1 oben
    pub fn share(&self, value: f64) -> f64 {
        let (bottom, top) = (self.ticks[0], self.ticks[self.ticks.len() - 1]);
        (value - bottom) / (top - bottom)
    }
}

/// Kleinster und groesster Wert, gestapelt zaehlt die Summe. Ganz ohne Werte beides 0
fn bounds(series: &[&Series], grid: Grid, stacked: bool) -> (f64, f64) {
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
    if lo > hi { (0.0, 0.0) } else { (lo, hi) }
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

/// Runde Ortszeiten auf der Zeitachse
struct Times {
    /// Abstand in Sekunden
    every: i64,
    times: Box<[i64]>,
}

impl Times {
    /// `offset` ist der Abstand der Ortszeit zu UTC in Sekunden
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

/// Beschriftung der Zeitachse: Position in Prozent und Text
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
        // Am Rand wuerde der Text abgeschnitten
        .filter(|(p, _)| (3.0..=97.0).contains(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::{Data, RANGES};

    const GRID: Grid = Grid {
        start: 0,
        step: 60,
        len: 2,
    };

    fn panel(stacked: bool, points: [[Option<f32>; 2]; 2]) -> Panel {
        let series = points.map(|points| Series {
            points: Box::from(points),
            ..Series::default()
        });
        Panel {
            stacked,
            data: Data {
                series: Vec::from(series),
                ..Data::default()
            },
            ..Panel::default()
        }
    }

    fn all(panel: &Panel) -> Vec<&Series> {
        panel.data.series.iter().collect()
    }

    #[test]
    fn wertebereich() {
        let points = [[Some(1.0), Some(4.0)], [Some(2.0), None]];
        let limits = |stacked| {
            let panel = panel(stacked, points);
            bounds(&all(&panel), GRID, stacked)
        };
        assert_eq!(limits(false), (1.0, 4.0));
        // Gestapelt immer ab 0, hoechste Summe ist 4
        assert_eq!(limits(true), (0.0, 4.0));
        let empty = panel(false, [[None; 2]; 2]);
        let empty = Axis::new(&empty, &all(&empty), GRID);
        assert!(empty.ticks.len() > 1 && empty.ticks.iter().all(|t| t.is_finite()));
    }

    #[test]
    fn hoehe() {
        let panel = panel(true, [[Some(60.0), None], [Some(40.0), None]]);
        let axis = Axis::new(&panel, &all(&panel), GRID);
        assert_eq!(*axis.ticks, [0.0, 25.0, 50.0, 75.0, 100.0]);
        assert_eq!([0.0, 50.0, 100.0].map(|v| axis.share(v)), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn uhrzeiten() {
        // 6 Stunden ab 00:20 Ortszeit, eine Stunde vor UTC
        let grid = Grid {
            start: 1200 - 3600,
            step: 60,
            len: 361,
        };
        let Times { every, times } = Times::new(grid, 3600);
        assert_eq!(every, 3600);
        assert_eq!(*times, [0, 3600, 7200, 10800, 14400, 18000]);
        // Bei jedem Zeitraum ein paar Beschriftungen, aber nie zu viele
        for (seconds, _) in RANGES {
            let len = seconds as usize / 60 + 1;
            let count = Times::new(Grid { len, ..grid }, 3600).times.len();
            assert!((3..=7).contains(&count), "{seconds}: {count}");
        }
    }
}
