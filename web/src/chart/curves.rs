use crate::plot::{Curve, Point};
use grafene_shared::{Grid, Series};
use std::slice;

/// In seconds
const MAX_GAP: i64 = 240;

fn runs(present: &[usize], step: i64) -> impl Iterator<Item = &[usize]> {
    present.chunk_by(move |a, b| b - a == 1 || (b - a) as i64 * step <= MAX_GAP)
}

pub(super) fn x(i: usize, len: usize) -> f32 {
    i as f32 / (len.max(2) - 1) as f32
}

/// Indices at which at least one of the series has a value
fn present(series: &[&Series], len: usize) -> Box<[usize]> {
    let has_value = |i: &usize| series.iter().any(|s| s.value(*i).is_some());
    (0..len).filter(has_value).collect()
}

pub(super) fn curves(
    series: &[&Series],
    grid: Grid,
    stacked: bool,
    y: impl Fn(f64) -> f64,
) -> Box<[Curve]> {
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

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use grafene_shared::Finite;

    pub const GRID: Grid = Grid {
        start: 0,
        step: 60,
        len: 3,
    };

    pub fn series<const N: usize>(points: [Option<f32>; N]) -> Series {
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
}
