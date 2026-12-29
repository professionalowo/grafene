//! Kurven als reine Rechnung: Punkte, Abstaende und welche Kurve unter der Maus liegt.
use grafene_shared::{Color, Size};

/// x und y laufen von 0 bis 1, y nach unten. `floor` ist der untere Rand der Flaeche
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub floor: f32,
}

pub struct Curve {
    pub color: Color,
    /// Deckkraft der Flaeche, 0 = nur Linie
    pub fill: f32,
    /// Zusammenhaengende Stuecke, dazwischen fehlen Messwerte
    pub runs: Box<[Box<[Point]>]>,
}

/// Stelle, gemessen von oben links: in CSS-Pixeln, bei `line` als Anteil von 0 bis 1
#[derive(Clone, Copy)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Point {
    /// Stelle auf der Linie
    pub(super) const fn top(&self) -> Position {
        Position {
            x: self.x,
            y: self.y,
        }
    }

    /// Stelle darunter, an der die Flaeche endet
    pub(super) const fn bottom(&self) -> Position {
        Position {
            x: self.x,
            y: self.floor,
        }
    }
}

/// Wert zwischen `from` und `to`, `share` laeuft von 0 bis 1
pub(super) const fn mix(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// Stueck einer Kurve zwischen zwei Messpunkten, in CSS-Pixeln
struct Segment {
    a: Point,
    z: Point,
}

impl Segment {
    /// Quadrierter Abstand zur Linie, zum Vergleichen braucht es keine Wurzel
    fn distance(&self, Position { x, y }: Position) -> f32 {
        let Self { a, z } = self;
        let (ax, ay) = (a.x - x, a.y - y);
        let (dx, dy) = (z.x - a.x, z.y - a.y);
        let along = -(ax * dx + ay * dy) / (dx * dx + dy * dy).max(1e-6);
        let along = along.clamp(0.0, 1.0);
        (ax + dx * along).powi(2) + (ay + dy * along).powi(2)
    }

    /// Liegt die Stelle in der Flaeche zwischen Linie und Unterkante?
    fn covers(&self, Position { x, y }: Position) -> bool {
        let Self { a, z } = self;
        let share = (x - a.x) / (z.x - a.x);
        let (top, bottom) = (mix(a.y, z.y, share), mix(a.floor, z.floor, share));
        (0.0..=1.0).contains(&share) && (top..=bottom).contains(&y)
    }
}

/// Anfang und Ende aller Stuecke, ein einzelner Punkt ist sein eigenes
fn pairs(run: &[Point]) -> impl Iterator<Item = (&Point, &Point)> {
    run.windows(run.len().clamp(1, 2))
        .map(|points| (&points[0], &points[points.len() - 1]))
}

/// Der Teil von `run`, dessen Stuecke den Bereich `from` bis `to` beruehren. Die Punkte sind nach
/// x sortiert, deshalb reicht eine Binaersuche
fn between(run: &[Point], from: f32, to: f32) -> &[Point] {
    let first = run.partition_point(|p| p.x < from);
    let end = run.partition_point(|p| p.x <= to);
    if first == run.len() || end == 0 {
        return &[];
    }
    // Je ein Punkt davor und danach, dort beginnen und enden die Stuecke am Rand
    &run[first.saturating_sub(1)..(end + 1).min(run.len())]
}

impl Curve {
    pub(super) fn pairs(&self) -> impl Iterator<Item = (&Point, &Point)> {
        self.runs.iter().flat_map(|run| pairs(run))
    }

    /// Nur Stuecke, die hoechstens `reach` links oder rechts der Stelle liegen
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

    /// Quadrierter Abstand zur Linie, None ausserhalb der Reichweite
    fn distance(&self, at: Position, size: Size) -> Option<f32> {
        const REACH: f32 = 8.0;
        self.segments(at, size, REACH)
            .map(|segment| segment.distance(at))
            .filter(|distance| *distance <= REACH * REACH)
            .min_by(f32::total_cmp)
    }

    fn covers(&self, at: Position, size: Size) -> bool {
        self.fill > 0.0 && self.segments(at, size, 0.0).any(|s| s.covers(at))
    }
}

/// Welche Kurve liegt an dieser Stelle?
/// Zuerst zaehlt die naechste Linie, danach die Flaeche, in der die Stelle liegt
pub fn hit(curves: &[Curve], at: Position, size: Size) -> Option<usize> {
    // Die letzte Kurve liegt obenauf und gewinnt bei Gleichstand
    let top_down = || curves.iter().enumerate().rev();
    let line = top_down()
        .filter_map(|(i, curve)| Some((i, curve.distance(at, size)?)))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(i, _)| i);
    let area = || top_down().find(|(_, curve)| curve.covers(at, size));
    line.or_else(|| area().map(|(i, _)| i))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::plot) const SIZE: Size = Size {
        width: 100.0,
        height: 100.0,
    };

    /// Waagrechte Kurve ueber die ganze Breite, die Flaeche reicht bis `floor`
    pub(in crate::plot) fn flat(y: f32, floor: f32, fill: f32) -> Curve {
        let point = |x| Point { x, y, floor };
        Curve {
            color: Color::Blue,
            fill,
            runs: Box::from([Box::from([point(0.0), point(0.5), point(1.0)])]),
        }
    }

    fn at(x: f32, y: f32) -> Position {
        Position { x, y }
    }

    #[test]
    fn linie_treffen() {
        let curves = [flat(0.2, 1.0, 0.0), flat(0.3, 1.0, 0.0)];
        assert_eq!(hit(&curves, at(50.0, 22.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(50.0, 28.0), SIZE), Some(1));
        // Bis 8 Pixel daneben zaehlt noch
        assert_eq!(hit(&curves, at(50.0, 38.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(50.0, 39.0), SIZE), None);
        // Bei Gleichstand gewinnt die obere
        let same = [flat(0.2, 1.0, 0.0), flat(0.2, 1.0, 0.0)];
        assert_eq!(hit(&same, at(50.0, 20.0), SIZE), Some(1));
        assert_eq!(hit(&[], at(50.0, 20.0), SIZE), None);
    }

    #[test]
    fn flaeche_treffen() {
        // Gestapelt: die zweite Kurve liegt auf der ersten
        let curves = [flat(0.6, 1.0, 0.35), flat(0.2, 0.6, 0.35)];
        assert_eq!(hit(&curves, at(25.0, 80.0), SIZE), Some(0));
        assert_eq!(hit(&curves, at(25.0, 40.0), SIZE), Some(1));
        assert_eq!(hit(&curves, at(25.0, 5.0), SIZE), None);
        // Nah an der Linie zaehlt sie, auch wenn die Stelle in der anderen Flaeche liegt
        assert_eq!(hit(&curves, at(25.0, 57.0), SIZE), Some(0));
    }

    /// Die Binaersuche muss dieselben Stuecke finden wie der Vergleich mit jedem einzelnen
    #[test]
    fn stuecke_im_bereich() {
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
    fn einzelner_punkt() {
        let point = Point {
            x: 0.5,
            y: 0.5,
            floor: 1.0,
        };
        let curve = Curve {
            runs: Box::from([Box::from([point])]),
            ..flat(0.0, 1.0, 0.0)
        };
        assert!(curve.pairs().eq([(&point, &point)]));
        assert_eq!(hit(&[curve], at(53.0, 50.0), SIZE), Some(0));
    }
}
