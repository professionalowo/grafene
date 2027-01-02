pub mod format;

use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

pub const RANGES: [(u32, &str); 5] = [
    (3_600, "1h"),
    (21_600, "6h"),
    (86_400, "1d"),
    (604_800, "7d"),
    (2_592_000, "30d"),
];
pub const DEFAULT_RANGE: u32 = 21_600;

/// Pixels for charts, grid cells for panels
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size<T = f32> {
    pub width: T,
    pub height: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardInfo {
    pub uid: Arc<str>,
    pub title: Arc<str>,
    /// The layout, all panels are still without data
    pub rows: Box<[Row]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Dashboard,
    Row(usize),
    Panel { row: usize, index: usize },
}

/// `old` must match the current title, so a stale page cannot rename the wrong entry
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rename {
    pub target: Target,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorChoice {
    Auto,
    Fixed(Color),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recolor {
    pub row: usize,
    pub index: usize,
    /// Must match the current title, like `Rename::old`
    pub title: Arc<str>,
    pub query: usize,
    pub series: Arc<str>,
    pub color: ColorChoice,
}

/// The variant order is the slot number in style.css
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    Gray,
    Blue,
    Orange,
    Teal,
    Yellow,
    Pink,
    Green,
    Violet,
    Red,
}

impl Color {
    /// In the order of automatic assignment
    pub const ALL: [(Self, &str); 9] = [
        (Self::Blue, "Blau"),
        (Self::Orange, "Orange"),
        (Self::Teal, "Türkis"),
        (Self::Yellow, "Gelb"),
        (Self::Pink, "Pink"),
        (Self::Green, "Grün"),
        (Self::Violet, "Violett"),
        (Self::Red, "Rot"),
        (Self::Gray, "Grau"),
    ];

    pub fn auto() -> impl Iterator<Item = Self> {
        let colors = Self::ALL.into_iter().map(|(color, _)| color);
        colors.filter(|color| *color != Self::Gray)
    }

    pub const fn css(self) -> &'static str {
        match self {
            Self::Gray => "var(--c0)",
            Self::Blue => "var(--c1)",
            Self::Orange => "var(--c2)",
            Self::Teal => "var(--c3)",
            Self::Yellow => "var(--c4)",
            Self::Pink => "var(--c5)",
            Self::Green => "var(--c6)",
            Self::Violet => "var(--c7)",
            Self::Red => "var(--c8)",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Blue => "blue",
            Self::Orange => "orange",
            Self::Teal => "teal",
            Self::Yellow => "yellow",
            Self::Pink => "pink",
            Self::Green => "green",
            Self::Violet => "violet",
            Self::Red => "red",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub uid: Arc<str>,
    pub grid: Grid,
    pub rows: Box<[Row]>,
    /// While this is set, the board shows the last valid state
    pub config_error: Option<String>,
    pub editable: bool,
}

/// Point `i` is at `start + i * step` in Unix seconds
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub start: i64,
    pub step: i64,
    pub len: usize,
}

impl Grid {
    pub const fn end(self) -> i64 {
        self.start + (self.len as i64 - 1) * self.step
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub title: Arc<str>,
    pub panels: Box<[Arc<Panel>]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub kind: Kind,
    pub title: Arc<str>,
    pub desc: Arc<str>,
    /// Width in 24ths of the page, height in grid units
    pub size: Size<u8>,
    pub unit: Unit,
    pub decimals: Option<u8>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Ascending, empty means no rating
    pub steps: Box<[Step]>,
    pub stacked: bool,
    pub by_container: bool,
    /// What `Kind::State` shows for 0 and 1
    pub texts: Option<[Arc<str>; 2]>,
    pub data: Data,
}

impl Panel {
    pub fn level(&self, value: f64) -> Option<Level> {
        let first = self.steps.first()?;
        let hit = self.steps.iter().rev().find(|step| value >= step.from);
        Some(hit.unwrap_or(first).level)
    }

    /// Without limits, 1 is good and everything else critical
    pub fn state(&self, value: f64) -> (Level, &str) {
        let on = value == 1.0;
        let level = self
            .level(value)
            .unwrap_or(if on { Level::Good } else { Level::Critical });
        let [off_text, on_text] = match &self.texts {
            Some([off, on]) => [&**off, &**on],
            None => ["AUS", "OK"],
        };
        (level, if on { on_text } else { off_text })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Stat,
    /// Like `Stat`, but shows a text for 0 or 1 instead of the number
    State,
    Gauge,
    Bars,
    Chart,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Short,
    Percent,
    Celsius,
    Bytes,
    BytesPerSec,
    BitsPerSec,
    Seconds,
    Hertz,
    PerSec,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Level {
    Good,
    Warn,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub from: f64,
    pub level: Level,
}

impl Step {
    pub const fn new(from: f64, level: Level) -> Self {
        Self { from, level }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub name: Arc<str>,
    pub value: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Data {
    pub now: Box<[Reading]>,
    pub series: Vec<Series>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub name: Arc<str>,
    pub color: Color,
    /// Index into the queries of the panel
    pub query: usize,
    /// The color is set in dashboards.toml, not assigned
    pub fixed: bool,
    #[serde(serialize_with = "rounded")]
    pub points: Box<[Option<f32>]>,
}

/// Keeps 5 significant digits
fn round(value: f32) -> f32 {
    if value == 0.0 {
        return value;
    }
    let value = f64::from(value);
    let scale = 10f64.powi(4 - value.abs().log10().floor() as i32);
    ((value * scale).round() / scale) as f32
}

fn rounded<S: Serializer>(points: &[Option<f32>], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(points.iter().map(|point| point.map(round)))
}

impl Series {
    pub fn value(&self, i: usize) -> Option<f64> {
        self.points.get(i).copied().flatten().map(f64::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let p = Panel {
            steps: Box::from([
                Step::new(f64::MIN, Level::Good),
                Step::new(70.0, Level::Warn),
                Step::new(90.0, Level::Critical),
            ]),
            ..Default::default()
        };
        assert_eq!(p.level(-5.0), Some(Level::Good));
        assert_eq!(p.level(70.0), Some(Level::Warn));
        assert_eq!(p.level(95.0), Some(Level::Critical));
        assert_eq!(Panel::default().level(1.0), None);
    }

    #[test]
    fn states() {
        let p = Panel::default();
        assert_eq!(p.state(1.0), (Level::Good, "OK"));
        assert_eq!(p.state(0.0), (Level::Critical, "AUS"));
        let p = Panel {
            steps: Box::from([
                Step::new(f64::MIN, Level::Good),
                Step::new(1.0, Level::Warn),
            ]),
            texts: Some(["Nein".into(), "Ja".into()]),
            ..Default::default()
        };
        assert_eq!(p.state(0.0), (Level::Good, "Nein"));
        assert_eq!(p.state(1.0), (Level::Warn, "Ja"));
    }

    #[test]
    fn rounds_points() {
        for (value, short) in [
            (0.0, 0.0),
            (12.345678, 12.346),
            (-0.001234567, -0.0012346),
            (999_999.0, 1_000_000.0),
            (1_234_567_890.0, 1_234_600_000.0),
            (42.0, 42.0),
        ] {
            assert_eq!(round(value), short);
        }
        assert!(round(f32::MAX).is_finite() && round(f32::from_bits(1)) > 0.0);

        let series = Series {
            points: Box::from([Some(12.345678), None]),
            ..Series::default()
        };
        let json = serde_json::to_string(&series).unwrap();
        assert!(json.ends_with(r#""points":[12.346,null]}"#), "{json}");
    }
}
