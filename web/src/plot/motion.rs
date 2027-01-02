use super::geometry::{Drawing, Point, mix};
use grafene_shared::Grid;
use leptos::{leptos_dom::helpers::AnimationFrameRequestHandle, prelude::*};
use std::sync::Arc;

/// In milliseconds, like `--glide` in style.css
const DURATION: f64 = 600.0;

/// What the edges of a plot stand for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    grid: Grid,
    bottom: f64,
    top: f64,
}

impl Frame {
    pub const fn new(grid: Grid, (bottom, top): (f64, f64)) -> Self {
        Self { grid, bottom, top }
    }

    /// 0 is the top, 1 the bottom
    pub fn y(&self, value: f64) -> f64 {
        (self.top - value) / (self.top - self.bottom)
    }

    /// Where `old` ended, `None` if time did not just move on
    fn end_of(&self, old: &Self) -> Option<f32> {
        let (new, old) = (self.grid, old.grid);
        let same = new.step == old.step && new.len == old.len;
        let moved = old.start < new.start && new.start < old.end();
        (same && moved).then(|| (old.end() - new.start) as f32 / (new.end() - new.start) as f32)
    }
}

/// A drawing whose newest points rise or fall from the last value before them
#[derive(Debug, PartialEq)]
pub(super) struct Update {
    pub drawing: Arc<Drawing>,
    /// Points up to here were on screen before
    known: f32,
}

impl Update {
    fn new(drawing: Arc<Drawing>, old: Option<&Self>) -> Self {
        let known = old.and_then(|old| drawing.frame.end_of(&old.drawing.frame));
        Self {
            drawing,
            known: known.unwrap_or(1.0),
        }
    }

    fn has_news(&self) -> bool {
        self.known < 1.0
    }

    /// Where each point of `run` starts and ends
    pub fn paths<'a>(&self, run: &'a [Point]) -> impl Iterator<Item = (Point, Point)> + use<'a> {
        const ROUNDING: f32 = 1e-5;
        let known = run.partition_point(|p| p.x <= self.known + ROUNDING);
        let last = known.checked_sub(1).map(|i| run[i]);
        run.iter().enumerate().map(move |(i, to)| {
            let from = last.filter(|_| i >= known);
            (from.map_or(*to, |from| Point { x: to.x, ..from }), *to)
        })
    }
}

/// `progress` runs from 0 to 1
pub(super) fn between((from, to): (Point, Point), progress: f32) -> Point {
    Point {
        x: to.x,
        y: mix(from.y, to.y, progress),
        floor: mix(from.floor, to.floor, progress),
    }
}

fn ease_out(share: f64) -> f64 {
    1.0 - (1.0 - share).powi(3)
}

fn now() -> f64 {
    window().performance().map_or(0.0, |p| p.now())
}

fn prefers_stillness() -> bool {
    let query = window().match_media("(prefers-reduced-motion: reduce)");
    query.ok().flatten().is_some_and(|q| q.matches())
}

#[derive(Clone, Copy)]
struct Motion {
    began: f64,
    progress: RwSignal<f32>,
    next: StoredValue<Option<AnimationFrameRequestHandle>>,
}

impl Motion {
    fn step(self) {
        let share = ((now() - self.began) / DURATION).clamp(0.0, 1.0);
        self.progress.set(ease_out(share) as f32);
        if share < 1.0 {
            let next = request_animation_frame_with_handle(move || self.step());
            self.next.set_value(next.ok());
        }
    }
}

/// The newest drawing and how far its new points have moved
pub(super) fn animate(drawing: Memo<Arc<Drawing>>) -> (Memo<Arc<Update>>, ReadSignal<f32>) {
    let update = Memo::new(move |old: Option<&Arc<Update>>| {
        Arc::new(Update::new(drawing.get(), old.map(|old| &**old)))
    });
    let progress = RwSignal::new(1.0);
    let next = StoredValue::new(None::<AnimationFrameRequestHandle>);
    let stop = move || {
        if let Some(handle) = next.try_update_value(Option::take).flatten() {
            handle.cancel();
        }
    };
    Effect::new(move || {
        stop();
        if update.with(|u| u.has_news()) && !prefers_stillness() {
            let began = now();
            Motion {
                began,
                progress,
                next,
            }
            .step();
        } else if progress.get_untracked() < 1.0 {
            progress.set(1.0);
        }
    });
    on_cleanup(stop);
    (update, progress.read_only())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::plot::Curve;

    pub(in crate::plot) fn resting(curves: impl Into<Box<[Curve]>>) -> Update {
        let (curves, frame) = (curves.into(), Frame::new(GRID, (0.0, 1.0)));
        Update::new(Arc::new(Drawing { curves, frame }), None)
    }

    const GRID: Grid = Grid {
        start: 1_800_000_000,
        step: 60,
        len: 11,
    };

    fn later(seconds: i64) -> Grid {
        Grid {
            start: GRID.start + seconds,
            ..GRID
        }
    }

    #[test]
    fn heights() {
        let frame = Frame::new(GRID, (10.0, 30.0));
        assert_eq!([30.0, 20.0, 10.0].map(|v| frame.y(v)), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn only_time_moves() {
        let old = Frame::new(GRID, (0.0, 1.0));
        let end = |grid, limits| Frame::new(grid, limits).end_of(&old);
        assert_eq!(end(later(60), (0.0, 1.0)), Some(0.9));
        assert_eq!(end(later(120), (0.0, 5.0)), Some(0.8));
        assert_eq!(end(GRID, (0.0, 5.0)), None);
        assert_eq!(end(later(600), (0.0, 1.0)), None);
        assert_eq!(end(later(-60), (0.0, 1.0)), None);
        assert_eq!(
            end(
                Grid {
                    len: 21,
                    ..later(60)
                },
                (0.0, 1.0)
            ),
            None
        );
    }

    #[test]
    fn new_points_start_at_the_last_value() {
        let drawing = |grid| {
            let frame = Frame::new(grid, (0.0, 1.0));
            let curves = Box::default();
            Arc::new(Drawing { curves, frame })
        };
        let first = Update::new(drawing(GRID), None);
        let second = Update::new(drawing(later(120)), Some(&first));
        assert!(!first.has_news() && second.has_news());

        let point = |(x, y, floor)| Point { x, y, floor };
        let run = [
            (0.7, 0.1, 1.0),
            (0.8, 0.2, 0.9),
            (0.9, 0.3, 0.8),
            (1.0, 0.6, 0.5),
        ]
        .map(point);
        let at = |update: &Update, run: &[Point], progress| -> Vec<f32> {
            let points = update.paths(run).map(|path| between(path, progress));
            points.flat_map(|p| [p.y, p.floor]).collect()
        };
        let rest = [0.1, 1.0, 0.2, 0.9, 0.3, 0.8, 0.6, 0.5];
        assert_eq!(at(&first, &run, 0.0), rest);
        assert_eq!(at(&second, &run, 1.0), rest);
        let start = [0.1, 1.0, 0.2, 0.9, 0.2, 0.9, 0.2, 0.9];
        assert_eq!(at(&second, &run, 0.0), start);
        // Without a value before it, a point has nowhere to come from
        assert_eq!(at(&second, &run[2..], 0.0), rest[4..]);
    }
}
