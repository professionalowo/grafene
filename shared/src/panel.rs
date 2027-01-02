use crate::{Data, Size};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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
    pub steps: Arc<[Step]>,
    pub stacked: bool,
    pub by_container: bool,
    /// What `Kind::State` shows for 0 and 1
    pub texts: Option<[Arc<str>; 2]>,
    pub data: Data,
}

impl Panel {
    pub fn level(&self, value: f64) -> Option<Level> {
        let first = self.steps.first()?;
        let hit = self.steps.iter().rfind(|step| value >= step.from);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let p = Panel {
            steps: Arc::from([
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
            steps: Arc::from([
                Step::new(f64::MIN, Level::Good),
                Step::new(1.0, Level::Warn),
            ]),
            texts: Some(["Nein".into(), "Ja".into()]),
            ..Default::default()
        };
        assert_eq!(p.state(0.0), (Level::Good, "Nein"));
        assert_eq!(p.state(1.0), (Level::Warn, "Ja"));
    }
}
