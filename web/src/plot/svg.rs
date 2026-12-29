//! Ersatz ohne WebGPU: dieselben Kurven als SVG.
use super::geometry::{Curve, Point, Position};
use leptos::prelude::*;
use std::fmt::Write;

/// Wie ein SVG-Pfad zum naechsten Punkt kommt
#[derive(Clone, Copy)]
enum Command {
    /// Hinspringen, ohne zu zeichnen
    Move,
    /// Linie von der letzten Stelle ziehen
    Line,
}

impl Command {
    const fn letter(self) -> char {
        match self {
            Self::Move => 'M',
            Self::Line => 'L',
        }
    }
}

/// Haengt eine Linie an den Pfad an, `command` gilt fuer den ersten Punkt
fn line(path: &mut impl Write, mut command: Command, points: impl Iterator<Item = Position>) {
    for Position { x, y } in points {
        let _ = write!(
            path,
            "{}{:.1} {:.1}",
            command.letter(),
            x * 1000.0,
            y * 1000.0
        );
        command = Command::Line;
    }
}

pub fn svg(curves: &[Curve], line_width: f32) -> impl IntoView + use<> {
    let paths = curves
        .iter()
        .map(|curve| {
            let (mut stroke, mut area) = (String::new(), String::new());
            for run in &curve.runs {
                let start = stroke.len();
                let upper = run.iter().map(Point::top);
                line(&mut stroke, Command::Move, upper);
                if run.len() == 1 {
                    // Strich der Laenge 0 ergibt einen Punkt
                    stroke.push_str("h0");
                } else if curve.fill > 0.0 {
                    // Oben hin wie die Linie, unten zurueck
                    area.push_str(&stroke[start..]);
                    let lower = run.iter().rev().map(Point::bottom);
                    line(&mut area, Command::Line, lower);
                    area.push('Z');
                }
            }
            let color = curve.color.css();
            view! {
                <path d=area fill=color.clone() fill-opacity=curve.fill.to_string() />
                <path d=stroke fill="none" stroke=color stroke-width=line_width.to_string() />
            }
        })
        .collect_view();
    view! {
        <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">{paths}</svg>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_pfad() {
        let mut path = String::new();
        let points = [(0.0, 0.5), (0.5, 0.25), (1.0, 1.0)];
        line(
            &mut path,
            Command::Move,
            points.map(|(x, y)| Position { x, y }).into_iter(),
        );
        assert_eq!(path, "M0.0 500.0L500.0 250.0L1000.0 1000.0");
    }
}
