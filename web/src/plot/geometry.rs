use super::motion::Frame;
use grafene_shared::{Color, Size};
use smallvec::SmallVec;

/// x and y run from 0 to 1, y downwards. `floor` is the lower edge of the area
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub floor: f32,
}

#[derive(Debug, PartialEq)]
pub struct Curve {
    pub color: Color,
    /// Opacity of the area, 0 draws only the line
    pub fill: f32,
    /// Connected parts, values are missing in between
    pub runs: SmallVec<[Box<[Point]>; 1]>,
}

#[derive(Debug, PartialEq)]
pub struct Drawing {
    /// The first one is at the bottom
    pub curves: Box<[Curve]>,
    /// The positions of the points refer to it
    pub frame: Frame,
}

/// Measured from the top left, in CSS pixels or as a share from 0 to 1
#[derive(Clone, Copy)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub(super) const fn top(&self) -> Position {
        Position {
            x: self.x,
            y: self.y,
        }
    }

    pub(super) const fn bottom(&self) -> Position {
        Position {
            x: self.x,
            y: self.floor,
        }
    }
}

pub(super) const fn mix(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// In CSS pixels
struct Segment {
    a: Point,
    z: Point,
}

impl Segment {
    fn squared_distance(&self, Position { x, y }: Position) -> f32 {
        let Self { a, z } = self;
        let (ax, ay) = (a.x - x, a.y - y);
        let (dx, dy) = (z.x - a.x, z.y - a.y);
        let along = -(ax * dx + ay * dy) / (dx * dx + dy * dy).max(1e-6);
        let along = along.clamp(0.0, 1.0);
        (ax + dx * along).powi(2) + (ay + dy * along).powi(2)
    }

    fn covers(&self, Position { x, y }: Position) -> bool {
        let Self { a, z } = self;
        let share = (x - a.x) / (z.x - a.x);
        let (top, bottom) = (mix(a.y, z.y, share), mix(a.floor, z.floor, share));
        (0.0..=1.0).contains(&share) && (top..=bottom).contains(&y)
    }
}

/// A single point is its own start and end
fn pairs(run: &[Point]) -> impl Iterator<Item = (&Point, &Point)> {
    run.windows(run.len().clamp(1, 2))
        .map(|points| (&points[0], &points[points.len() - 1]))
}

/// The part of `run` whose segments touch `from..=to`. Points are sorted by x
fn between(run: &[Point], from: f32, to: f32) -> &[Point] {
    let first = run.partition_point(|p| p.x < from);
    let end = run.partition_point(|p| p.x <= to);
    if first == run.len() || end == 0 {
        return &[];
    }
    // Segments at the edge start or end one point outside
    &run[first.saturating_sub(1)..(end + 1).min(run.len())]
}

impl Curve {
    fn segments(&self, at: Position, size: Size, reach: f32) -> impl Iterator<Item = Segment> {
        let from = (at.x - reach) / size.width;
        let to = (at.x + reach) / size.width;
        let scale = move |p: &Point| Point {
            x: p.x * size.width,
            y: p.y * size.height,
            floor: p.floor * size.height,
        };
        self.runs
            .iter()
            .flat_map(move |run| pairs(between(run, from, to)))
            .map(move |(a, z)| Segment {
                a: scale(a),
                z: scale(z),
            })
    }

    fn squared_distance(&self, at: Position, size: Size) -> Option<f32> {
        const REACH: f32 = 8.0;
        self.segments(at, size, REACH)
            .map(|segment| segment.squared_distance(at))
            .filter(|distance| *distance <= REACH * REACH)
            .min_by(f32::total_cmp)
    }

    fn covers(&self, at: Position, size: Size) -> bool {
        self.fill > 0.0 && self.segments(at, size, 0.0).any(|s| s.covers(at))
    }
}

/// The nearest line wins, then the area that contains the position
pub fn hit(curves: &[Curve], at: Position, size: Size) -> Option<usize> {
    // The last curve is on top and wins ties
    let top_down = || curves.iter().enumerate().rev();
    let line = top_down()
        .filter_map(|(i, curve)| Some((i, curve.squared_distance(at, size)?)))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(i, _)| i);
    let area = || top_down().find(|(_, curve)| curve.covers(at, size));
    line.or_else(|| area().map(|(i, _)| i))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use smallvec::smallvec;

    pub(in crate::plot) const SIZE: Size = Size {
        width: 100.0,
        height: 100.0,
    };

    pub(in crate::plot) fn flat(y: f32, floor: f32, fill: f32) -> Curve {
        let point = |x| Point { x, y, floor };
        Curve {
            color: Color::Blue,
            fill,
            runs: smallvec![Box::from([point(0.0), point(0.5), point(1.0)])],
        }
    }

    fn at(x: f32, y: f32) -> Position {
        Position { x, y }
    }

    #[test]
    fn hits_line() {
        let curves = [flat(0.2, 1.0, 0.0), flat(0.3, 1.0, 0.0)];
        assert_eq!(hit(&curves, at(50.0, 22.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(50.0, 28.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(50.0, 38.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(50.0, 39.0), SIZE), None);
        let same = [flat(0.2, 1.0, 0.0), flat(0.2, 1.0, 0.0)];
        assert_eq!(hit(&same, at(50.0, 20.0), SIZE), Some(1));
        assert_eq!(hit(&[], at(50.0, 20.0), SIZE), None);
    }

    #[test]
    fn hits_area() {
        let curves = [flat(0.6, 1.0, 0.35), flat(0.2, 0.6, 0.35)];
        assert_eq!(hit(&curves, at(25.0, 80.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(25.0, 40.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(25.0, 5.0), SIZE), None);
        assert_eq!(hit(&curves, at(25.0, 57.0), SIZE), Some(0));
    }

    #[test]
    fn segments_in_range() {
        let point = |x: i32| Point {
            x: x as f32,
            y: 0.0,
            floor: 1.0,
        };
        let all = [0, 1, 2, 5, 6, 9].map(point);
        for len in 0..=all.len() {
            let run = &all[..len];
            for from in -2..12 {
                for to in from..12 {
                    let (from, to) = (from as f32, to as f32);
                    let touches = |(a, z): &(&Point, &Point)| a.x <= to && from <= z.x;
                    let found = pairs(between(run, from, to));
                    assert!(found.eq(pairs(run).filter(touches)), "{len}: {from} {to}");
                }
            }
        }
    }

    #[test]
    fn single_point() {
        let point = Point {
            x: 0.5,
            y: 0.5,
            floor: 1.0,
        };
        let curve = Curve {
            runs: smallvec![Box::from([point])],
            ..flat(0.0, 1.0, 0.0)
        };
        assert!(pairs(&curve.runs[0]).eq([(&point, &point)]));
        assert_eq!(hit(&[curve], at(53.0, 50.0), SIZE), Some(0));
    }
}
