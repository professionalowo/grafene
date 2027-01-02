mod edit;
mod error;
mod store;

pub use error::EditError;
pub use store::Store;

use error::{PanelError, ParseError};
use grafene_shared::{self as shared, Color, Data, Kind, Level, Size, Step, Unit};
use itertools::Itertools;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const BUILT_IN: &str = include_str!("../../../dashboards.toml");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boards {
    /// The place in the list is the color
    #[serde(default)]
    pub containers: Box<[Container]>,
    #[serde(rename = "dashboard")]
    pub list: Box<[Board]>,
}

impl Boards {
    fn position(&self, uid: &str) -> Option<usize> {
        self.list.iter().position(|b| *b.uid == *uid)
    }

    pub fn find(&self, uid: &str) -> Option<&Board> {
        self.list.iter().find(|b| *b.uid == *uid)
    }
}

/// Restricted characters, because the name is inserted into queries
#[derive(Debug, PartialEq, Deserialize)]
#[serde(try_from = "Box<str>")]
pub struct Container(Box<str>);

impl TryFrom<Box<str>> for Container {
    type Error = String;

    fn try_from(name: Box<str>) -> Result<Self, String> {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        if name.is_empty() || !name.bytes().all(allowed) {
            return Err(format!("\"{name}\" ist kein gueltiger Containername"));
        }
        Ok(Self(name))
    }
}

impl Container {
    pub const fn name(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub uid: Arc<str>,
    pub title: Arc<str>,
    #[serde(rename = "row")]
    pub rows: Box<[Row]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub title: Arc<str>,
    #[serde(rename = "panel")]
    pub panels: Box<[Panel]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub title: Arc<str>,
    #[serde(default)]
    pub desc: Arc<str>,
    query: Option<Box<str>>,
    legend: Option<Box<str>>,
    color: Option<Color>,
    /// Always filled after loading, even if the file only has `query`
    #[serde(default)]
    pub queries: Vec<Query>,
    #[serde(default)]
    pub unit: Unit,
    pub decimals: Option<u8>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    warn: Option<f64>,
    critical: Option<f64>,
    warn_below: Option<f64>,
    critical_below: Option<f64>,
    w: Option<u8>,
    h: Option<u8>,
    #[serde(default)]
    pub stacked: bool,
    #[serde(default)]
    pub by_container: bool,
    texts: Option<[Arc<str>; 2]>,
    /// By series name, for queries that return several series
    #[serde(default)]
    pub colors: HashMap<Box<str>, Color>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub query: Box<str>,
    #[serde(default)]
    pub legend: Box<str>,
    pub color: Option<Color>,
}

impl Board {
    pub fn layout(&self) -> Box<[shared::Row]> {
        let rows = self.rows.iter().map(|row| shared::Row {
            title: row.title.clone(),
            panels: row
                .panels
                .iter()
                .map(|panel| Arc::new(panel.with_data(Data::default())))
                .collect(),
        });
        rows.collect()
    }
}

impl Panel {
    pub fn with_data(&self, data: Data) -> shared::Panel {
        shared::Panel {
            kind: self.kind,
            title: self.title.clone(),
            desc: self.desc.clone(),
            size: self.size(),
            unit: self.unit,
            decimals: self.decimals,
            min: self.min,
            max: self.max,
            steps: self.steps(),
            stacked: self.stacked,
            by_container: self.by_container,
            texts: self.texts.clone(),
            data,
        }
    }

    pub fn size(&self) -> Size<u8> {
        let (width, height) = match self.kind {
            Kind::Stat => (6, 5),
            Kind::State => (24, 4),
            Kind::Gauge => (4, 6),
            Kind::Bars | Kind::Chart => (12, 8),
        };
        Size {
            width: self.w.unwrap_or(width),
            height: self.h.unwrap_or(height),
        }
    }

    pub fn steps(&self) -> Box<[Step]> {
        let below = self.warn_below.is_some() || self.critical_below.is_some();
        if !below && self.warn.is_none() && self.critical.is_none() {
            return Box::default();
        }
        let mut steps = Vec::with_capacity(3);
        if below {
            let mut from = f64::MIN;
            for (limit, level) in [
                (self.critical_below, Level::Critical),
                (self.warn_below, Level::Warn),
            ] {
                if let Some(limit) = limit {
                    steps.push(Step::new(from, level));
                    from = limit;
                }
            }
            steps.push(Step::new(from, Level::Good));
        } else {
            steps.push(Step::new(f64::MIN, Level::Good));
            steps.extend(self.warn.map(|v| Step::new(v, Level::Warn)));
            steps.extend(self.critical.map(|v| Step::new(v, Level::Critical)));
        }
        steps.into_boxed_slice()
    }

    fn prepare(&mut self, containers: &str) -> Result<(), PanelError> {
        self.collect_queries()?;
        for q in &mut self.queries {
            if q.query.contains("$containers") {
                q.query = q.query.replace("$containers", containers).into();
            }
        }
        self.check_colors()?;
        self.check_limits()?;
        if self.texts.is_some() && self.kind != Kind::State {
            return Err(PanelError::Texts);
        }
        let Size { width, height } = self.size();
        if !(1..=24).contains(&width) || !(1..=40).contains(&height) {
            return Err(PanelError::Size);
        }
        if matches!((self.min, self.max), (Some(min), Some(max)) if min >= max) {
            return Err(PanelError::Range);
        }
        Ok(())
    }

    fn collect_queries(&mut self) -> Result<(), PanelError> {
        match (self.query.take(), self.queries.is_empty()) {
            (Some(query), true) => self.queries.push(Query {
                query,
                legend: self.legend.take().unwrap_or_default(),
                color: self.color.take(),
            }),
            (None, false) if self.legend.is_none() && self.color.is_none() => {}
            (None, false) => {
                return Err(PanelError::MisplacedQueryField);
            }
            (Some(_), false) => return Err(PanelError::AmbiguousQuery),
            (None, true) => return Err(PanelError::MissingQuery),
        }
        Ok(())
    }

    fn check_colors(&self) -> Result<(), PanelError> {
        let colored = !self.colors.is_empty() || self.queries.iter().any(|q| q.color.is_some());
        let allowed = !self.by_container && matches!(self.kind, Kind::Chart | Kind::Stat);
        if colored && !allowed {
            return Err(PanelError::Colors);
        }
        Ok(())
    }

    fn check_limits(&self) -> Result<(), PanelError> {
        let above = [self.warn, self.critical];
        let below = [self.warn_below, self.critical_below];
        // TOML allows nan and inf, JSON does not
        if above.iter().chain(&below).flatten().any(|v| !v.is_finite()) {
            return Err(PanelError::NonFiniteLimit);
        }
        if above.iter().any(Option::is_some) && below.iter().any(Option::is_some) {
            return Err(PanelError::MixedLimits);
        }
        if !self.steps().is_sorted_by(|a, b| a.from < b.from) {
            return Err(PanelError::LimitOrder);
        }
        Ok(())
    }
}

fn parse(text: &str) -> Result<Boards, ParseError> {
    let mut boards: Boards = toml::from_str(text)?;
    if boards.list.is_empty() {
        return Err(ParseError::NoDashboards);
    }
    let containers = boards.containers.iter().map(Container::name).join("|");
    let mut uids = HashSet::new();
    for board in &mut boards.list {
        let uid = &board.uid;
        if uid.is_empty()
            || !uid
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(ParseError::InvalidUid(uid.clone()));
        }
        if !uids.insert(&**uid) {
            return Err(ParseError::DuplicateUid(uid.clone()));
        }
        for panel in board.rows.iter_mut().flat_map(|r| &mut r.panels) {
            panel
                .prepare(&containers)
                .map_err(|source| ParseError::Panel {
                    uid: uid.clone(),
                    title: panel.title.clone(),
                    source,
                })?;
        }
    }
    Ok(boards)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(fields: &str) -> Result<Boards, ParseError> {
        parse(&format!(
            "containers = ['a', 'b']\n[[dashboard]]\nuid = 'x'\ntitle = 'X'\n[[dashboard.row]]\ntitle = 'R'\n[[dashboard.row.panel]]\ntype = 'stat'\ntitle = 'P'\n{fields}"
        ))
    }

    #[test]
    fn built_in_file_is_valid() {
        assert_eq!(parse(BUILT_IN).unwrap().list.len(), 5);
    }

    #[test]
    fn reads_fields() {
        let b = panel("query = 'x{name=~\"$containers\"}'\nwarn_below = 600").unwrap();
        let p = &b.list[0].rows[0].panels[0];
        assert_eq!(&*p.queries[0].query, "x{name=~\"a|b\"}");
        assert_eq!(
            *p.steps(),
            [
                Step::new(f64::MIN, Level::Warn),
                Step::new(600.0, Level::Good)
            ]
        );
        assert_eq!(
            p.size(),
            Size {
                width: 6,
                height: 5
            }
        );
        let b = panel("query = 'x'\nwarn_below = 99\ncritical_below = 90").unwrap();
        assert_eq!(
            *b.list[0].rows[0].panels[0].steps(),
            [
                Step::new(f64::MIN, Level::Critical),
                Step::new(90.0, Level::Warn),
                Step::new(99.0, Level::Good)
            ]
        );
    }

    #[test]
    fn reports_errors() {
        for (fields, part) in [
            ("", "query fehlt"),
            ("query = 'x'\nqueries = [{ query = 'y' }]", "nicht beides"),
            ("query = 'x'\nwarn = 5\ncritical = 3", "strenger"),
            ("query = 'x'\nwarn = 5\nwarn_below = 3", "nicht mischen"),
            ("query = 'x'\nw = 25", "1-24"),
            ("query = 'x'\nwarn = nan", "normale Zahlen"),
            ("query = 'x'\ncritical_below = inf", "normale Zahlen"),
            ("query = 'x'\ncolor = 'lila'", "lila"),
            (
                "query = 'x'\ncolor = 'red'\nby_container = true",
                "gehen nur bei",
            ),
            ("query = 'x'\ntexts = ['Nein', 'Ja']", "nur bei state"),
            ("query = 'x'\nfarbe = 'rot'", "farbe"),
            ("query = 'x'\nunit = 'liter'", "liter"),
        ] {
            let error = panel(fields).unwrap_err().to_string();
            assert!(error.contains(part), "{fields}: {error}");
        }
    }

    #[test]
    fn accepts_more_containers_than_colors() {
        let names: Vec<_> = (0..=Color::auto().count())
            .map(|i| format!("c{i}"))
            .collect();
        let text = format!(
            "containers = {names:?}\n[[dashboard]]\nuid = 'x'\ntitle = 'X'\n[[dashboard.row]]\ntitle = 'R'\n[[dashboard.row.panel]]\ntype = 'state'\ntitle = 'P'\nquery = '$containers'"
        );
        let boards = parse(&text).unwrap();
        assert_eq!(
            *boards.list[0].rows[0].panels[0].queries[0].query,
            names.join("|")
        );
    }

    #[test]
    fn container_names() {
        let read = |name: &str| Container::try_from(Box::from(name));
        assert_eq!(
            read("node-exporter_1.a").unwrap().name(),
            "node-exporter_1.a"
        );
        for bad in ["", "a|b", "a\"}", "a b", "ä"] {
            assert!(read(bad).is_err(), "{bad}");
        }
        let text = BUILT_IN.replacen("containers = [\"", "containers = [\".*", 1);
        assert!(
            parse(&text)
                .unwrap_err()
                .to_string()
                .contains("kein gueltiger Containername")
        );
    }
}
