//! Typen, die Server und Browser gemeinsam benutzen.
pub mod format;

use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

/// Auswaehlbare Zeitraeume: Sekunden und Beschriftung
pub const RANGES: [(u32, &str); 5] = [
    (3_600, "1h"),
    (21_600, "6h"),
    (86_400, "1d"),
    (604_800, "7d"),
    (2_592_000, "30d"),
];
pub const DEFAULT_RANGE: u32 = 21_600;

/// Bei Diagrammen in Pixeln, bei Panels in Rasterfeldern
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
}

/// Was umbenannt wird, gezaehlt ab 0 in der Reihenfolge der Datei
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Dashboard,
    Row(usize),
    Panel { row: usize, index: usize },
}

/// Umbenennen. `old` schuetzt davor, nach einer Aenderung an der Datei das Falsche zu treffen
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rename {
    pub target: Target,
    pub old: String,
    pub new: String,
}

/// Farbe einer Kurve aendern, None waehlt sie wieder automatisch
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recolor {
    pub row: usize,
    pub index: usize,
    /// Titel des Panels, schuetzt wie `old` bei Rename
    pub title: String,
    pub query: usize,
    pub series: String,
    pub color: Option<Color>,
}

/// Farbplaetze der Oberflaeche, die Werte fuer Hell und Dunkel stehen in style.css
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
    /// Mit deutschem Namen, in der Reihenfolge der automatischen Vergabe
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

    /// Farben der automatischen Vergabe, Grau bleibt fuer den Rest
    pub fn auto() -> impl Iterator<Item = Self> {
        let colors = Self::ALL.into_iter().map(|(color, _)| color);
        colors.filter(|color| *color != Self::Gray)
    }

    /// Verweis auf den Farbplatz in style.css
    pub fn css(self) -> String {
        format!("var(--c{})", self as u8)
    }

    /// Schreibweise in dashboards.toml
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

/// Ein Dashboard samt Messwerten
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub uid: Arc<str>,
    pub grid: Grid,
    pub rows: Box<[Row]>,
    /// Gesetzt, wenn dashboards.toml fehlerhaft ist und der letzte gueltige Stand gezeigt wird
    pub config_error: Option<String>,
    /// Ob Aenderungen gespeichert werden koennen, bei den eingebauten Dashboards nicht
    pub editable: bool,
}

/// Gemeinsame Zeitachse aller Verlaeufe: Punkt i liegt bei `start + i * step` (Unix-Sekunden)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub start: i64,
    pub step: i64,
    pub len: usize,
}

impl Grid {
    /// Zeitpunkt des letzten Punkts
    pub const fn end(self) -> i64 {
        self.start + (self.len as i64 - 1) * self.step
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub title: Arc<str>,
    /// Arc: Im Browser zeigen mehrere Teile der Seite dasselbe Panel, ohne die Messwerte zu kopieren
    pub panels: Box<[Arc<Panel>]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub kind: Kind,
    pub title: Arc<str>,
    pub desc: Arc<str>,
    /// Breite in 24steln, Hoehe in Rastereinheiten (wie bei Grafana)
    pub size: Size<u8>,
    pub unit: Unit,
    pub decimals: Option<u8>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Ab welchem Wert welche Stufe gilt, aufsteigend. Leer = keine Bewertung
    pub steps: Box<[Step]>,
    pub stacked: bool,
    pub by_container: bool,
    pub data: Data,
}

impl Panel {
    pub fn level(&self, value: f64) -> Option<Level> {
        let first = self.steps.first()?;
        let hit = self.steps.iter().rev().find(|step| value >= step.from);
        Some(hit.unwrap_or(first).level)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Stat,
    /// Wie Stat, zeigt aber OK/AUS statt der Zahl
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

/// Ab `from` gilt `level`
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

/// Aktueller Wert einer Kurve
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub name: String,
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
    pub name: String,
    pub color: Color,
    /// Aus welcher Abfrage des Panels
    pub query: usize,
    /// Farbe in dashboards.toml festgelegt, nicht automatisch
    pub fixed: bool,
    /// f32 reicht zum Zeichnen. Im JSON stehen nur die ersten Ziffern, siehe `round`
    #[serde(serialize_with = "rounded")]
    pub points: Box<[Option<f32>]>,
}

/// Rundet auf 5 gueltige Ziffern. Angezeigt werden etwa 3, der Rest macht nur die Antwort groesser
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
    /// Wert an Punkt `i`, None bei einer Luecke. Gerechnet wird mit f64
    pub fn value(&self, i: usize) -> Option<f64> {
        self.points.get(i).copied().flatten().map(f64::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen() {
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
    fn gerundete_punkte() {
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
        // Auch die groessten und kleinsten Werte bleiben gueltig
        assert!(round(f32::MAX).is_finite() && round(f32::from_bits(1)) > 0.0);

        let series = Series {
            points: Box::from([Some(12.345678), None]),
            ..Series::default()
        };
        let json = serde_json::to_string(&series).unwrap();
        assert!(json.ends_with(r#""points":[12.346,null]}"#), "{json}");
    }
}
