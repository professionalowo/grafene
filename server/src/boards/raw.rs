use super::{
    Board, Boards, Container, Panel, Query, Row,
    error::{PanelError, ParseError},
};
use grafene_shared::{self as shared, Color, Data, Kind, Level, Size, Step, Unit};
use itertools::Itertools;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// dashboards.toml as written, `build` checks it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawBoards {
    #[serde(default)]
    containers: Box<[Container]>,
    dashboard: Vec<RawBoard>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBoard {
    uid: Arc<str>,
    title: Arc<str>,
    row: Vec<RawRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRow {
    title: Arc<str>,
    panel: Vec<RawPanel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPanel {
    #[serde(rename = "type")]
    kind: Kind,
    title: Arc<str>,
    #[serde(default)]
    desc: Arc<str>,
    query: Option<Box<str>>,
    legend: Option<Box<str>>,
    color: Option<Color>,
    #[serde(default)]
    queries: Vec<Query>,
    #[serde(default)]
    unit: Unit,
    decimals: Option<u8>,
    min: Option<f64>,
    max: Option<f64>,
    warn: Option<f64>,
    critical: Option<f64>,
    warn_below: Option<f64>,
    critical_below: Option<f64>,
    w: Option<u8>,
    h: Option<u8>,
    #[serde(default)]
    stacked: bool,
    #[serde(default)]
    by_container: bool,
    texts: Option<[Arc<str>; 2]>,
    #[serde(default)]
    colors: HashMap<Box<str>, Color>,
}

impl RawBoards {
    pub(super) fn build(self) -> Result<Boards, ParseError> {
        if self.dashboard.is_empty() {
            return Err(ParseError::NoDashboards);
        }
        let mut uids = HashSet::new();
        for RawBoard { uid, .. } in &self.dashboard {
            let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
            if uid.is_empty() || !uid.bytes().all(allowed) {
                return Err(ParseError::InvalidUid(uid.clone()));
            }
            if !uids.insert(uid) {
                return Err(ParseError::DuplicateUid(uid.clone()));
            }
        }
        let containers = self.containers.iter().map(Container::name).join("|");
        let boards = self.dashboard.into_iter();
        Ok(Boards {
            list: boards.map(|b| b.build(&containers)).try_collect()?,
            containers: self.containers,
        })
    }
}

impl RawBoard {
    fn build(self, containers: &str) -> Result<Board, ParseError> {
        let Self { uid, title, row } = self;
        let panel = |panel: RawPanel| {
            let title = panel.title.clone();
            panel.build(containers).map_err(|source| ParseError::Panel {
                uid: uid.clone(),
                title,
                source,
            })
        };
        let rows = row.into_iter().map(|row| {
            Ok::<_, ParseError>(Row {
                title: row.title,
                panels: row.panel.into_iter().map(panel).try_collect()?,
            })
        });
        Ok(Board {
            rows: rows.try_collect()?,
            title,
            uid: uid.clone(),
        })
    }
}

impl RawPanel {
    fn build(self, containers: &str) -> Result<Panel, PanelError> {
        let mut queries = match (self.query, self.queries) {
            (Some(query), queries) if queries.is_empty() => vec![Query {
                query,
                legend: self.legend.unwrap_or_default(),
                color: self.color,
            }],
            (Some(_), _) => return Err(PanelError::AmbiguousQuery),
            (None, queries) if queries.is_empty() => return Err(PanelError::MissingQuery),
            (None, _) if self.legend.is_some() || self.color.is_some() => {
                return Err(PanelError::MisplacedQueryField);
            }
            (None, queries) => queries,
        };
        for Query { query, .. } in &mut queries {
            if query.contains("$containers") {
                *query = query.replace("$containers", containers).into();
            }
        }
        let colored = !self.colors.is_empty() || queries.iter().any(|q| q.color.is_some());
        let colorable = !self.by_container && matches!(self.kind, Kind::Chart | Kind::Stat);
        if colored && !colorable {
            return Err(PanelError::Colors);
        }
        let steps = steps(
            [self.warn, self.critical],
            [self.warn_below, self.critical_below],
        )?;
        if self.texts.is_some() && self.kind != Kind::State {
            return Err(PanelError::Texts);
        }
        let default = default_size(self.kind);
        let size = Size {
            width: self.w.unwrap_or(default.width),
            height: self.h.unwrap_or(default.height),
        };
        if !(1..=24).contains(&size.width) || !(1..=40).contains(&size.height) {
            return Err(PanelError::Size);
        }
        if matches!((self.min, self.max), (Some(min), Some(max)) if min >= max) {
            return Err(PanelError::Range);
        }
        Ok(Panel {
            layout: Arc::new(shared::Panel {
                kind: self.kind,
                title: self.title,
                desc: self.desc,
                size,
                unit: self.unit,
                decimals: self.decimals,
                min: self.min,
                max: self.max,
                steps,
                stacked: self.stacked,
                by_container: self.by_container,
                texts: self.texts,
                data: Data::Pending,
            }),
            queries: queries.into(),
            colors: self.colors,
        })
    }
}

const fn default_size(kind: Kind) -> Size<u8> {
    let (width, height) = match kind {
        Kind::Stat => (6, 5),
        Kind::State => (24, 4),
        Kind::Gauge => (4, 6),
        Kind::Bars | Kind::Chart => (12, 8),
    };
    Size { width, height }
}

/// Both pairs are warn and critical
fn steps(above: [Option<f64>; 2], below: [Option<f64>; 2]) -> Result<Arc<[Step]>, PanelError> {
    // TOML allows nan and inf, JSON does not
    if above.iter().chain(&below).flatten().any(|v| !v.is_finite()) {
        return Err(PanelError::NonFiniteLimit);
    }
    let mut steps = vec![];
    match (above, below) {
        ([None, None], [None, None]) => {}
        ([warn, critical], [None, None]) => {
            steps.push(Step::new(f64::MIN, Level::Good));
            steps.extend(warn.map(|limit| Step::new(limit, Level::Warn)));
            steps.extend(critical.map(|limit| Step::new(limit, Level::Critical)));
        }
        ([None, None], [warn, critical]) => {
            let mut from = f64::MIN;
            for (limit, level) in [(critical, Level::Critical), (warn, Level::Warn)] {
                if let Some(limit) = limit {
                    steps.push(Step::new(from, level));
                    from = limit;
                }
            }
            steps.push(Step::new(from, Level::Good));
        }
        _ => return Err(PanelError::MixedLimits),
    }
    if !steps.is_sorted_by(|a, b| a.from < b.from) {
        return Err(PanelError::LimitOrder);
    }
    Ok(steps.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_become_steps() {
        use Level::{Critical, Good, Warn};
        const LOW: f64 = f64::MIN;
        let none = [None, None];
        for (above, below, expected) in [
            (none, none, &[][..]),
            ([Some(7.0), None], none, &[(LOW, Good), (7.0, Warn)]),
            ([None, Some(9.0)], none, &[(LOW, Good), (9.0, Critical)]),
            (
                [Some(7.0), Some(9.0)],
                none,
                &[(LOW, Good), (7.0, Warn), (9.0, Critical)],
            ),
            (none, [Some(7.0), None], &[(LOW, Warn), (7.0, Good)]),
            (none, [None, Some(3.0)], &[(LOW, Critical), (3.0, Good)]),
            (
                none,
                [Some(7.0), Some(3.0)],
                &[(LOW, Critical), (3.0, Warn), (7.0, Good)],
            ),
        ] {
            let steps = steps(above, below).unwrap();
            let steps: Vec<_> = steps.iter().map(|s| (s.from, s.level)).collect();
            assert_eq!(steps, expected);
        }
    }
}
