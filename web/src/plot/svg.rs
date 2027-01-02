use super::{
    geometry::{Point, Position},
    motion::{Update, between},
};
use leptos::prelude::*;
use std::{fmt::Write, sync::Arc};

#[derive(Clone, Copy)]
enum Command {
    Move,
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

/// `command` applies to the first point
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

fn paths(update: &Update, progress: f32, line_width: f32) -> impl IntoView + use<> {
    let curves = update.drawing.curves.iter();
    curves
        .map(|curve| {
            let (mut stroke, mut area) = (String::new(), String::new());
            for run in &curve.runs {
                let run: Box<[Point]> = update.paths(run).map(|p| between(p, progress)).collect();
                let start = stroke.len();
                let upper = run.iter().map(Point::top);
                line(&mut stroke, Command::Move, upper);
                if run.len() == 1 {
                    // A line of length 0 draws a dot
                    stroke.push_str("h0");
                } else if curve.fill > 0.0 {
                    area.push_str(&stroke[start..]);
                    let lower = run.iter().rev().map(Point::bottom);
                    line(&mut area, Command::Line, lower);
                    area.push('Z');
                }
            }
            let color = curve.color.css();
            view! {
                <path d=area fill=color fill-opacity=curve.fill.to_string() />
                <path d=stroke fill="none" stroke=color stroke-width=line_width.to_string() />
            }
        })
        .collect_view()
}

#[component]
pub fn SvgPlot(
    update: Memo<Arc<Update>>,
    progress: ReadSignal<f32>,
    line_width: f32,
) -> impl IntoView {
    view! {
        <svg viewBox="0 0 1000 1000" preserveAspectRatio="none" aria-hidden="true">
            {move || update.with(|u| paths(u, progress.get(), line_width))}
        </svg>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_path() {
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
