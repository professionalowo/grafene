mod edit;
mod error;
mod raw;
mod store;

pub use error::{EditError, OpenError};
pub use store::Store;

use error::{InvalidContainerName, ParseError};
use grafene_shared::{self as shared, Color, Data};
use raw::RawBoards;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};

const BUILT_IN: &str = include_str!("../../../dashboards.toml");

#[derive(Debug)]
pub struct Boards {
    /// The place in the list is the color
    pub containers: Box<[Container]>,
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
    type Error = InvalidContainerName;

    fn try_from(name: Box<str>) -> Result<Self, Self::Error> {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        if name.is_empty() || !name.bytes().all(allowed) {
            return Err(InvalidContainerName(name));
        }
        Ok(Self(name))
    }
}

impl Container {
    pub const fn name(&self) -> &str {
        &self.0
    }
}

#[derive(Debug)]
pub struct Board {
    pub uid: Arc<str>,
    pub title: Arc<str>,
    pub rows: Box<[Row]>,
}

#[derive(Debug)]
pub struct Row {
    pub title: Arc<str>,
    pub panels: Box<[Panel]>,
}

#[derive(Debug)]
pub struct Panel {
    /// What the browser gets, still without data
    pub layout: Arc<shared::Panel>,
    pub queries: Box<[Query]>,
    /// By series name, for queries that return several series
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
            panels: row.panels.iter().map(|p| p.layout.clone()).collect(),
        });
        rows.collect()
    }
}

impl Panel {
    pub fn with_data(&self, data: Data) -> shared::Panel {
        shared::Panel {
            data,
            ..(*self.layout).clone()
        }
    }
}

fn parse(text: &str) -> Result<Boards, ParseError> {
    toml::from_str::<RawBoards>(text)?.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::{Level, Size, Step};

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
            *p.layout.steps,
            [
                Step::new(f64::MIN, Level::Warn),
                Step::new(600.0, Level::Good)
            ]
        );
        assert_eq!(
            p.layout.size,
            Size {
                width: 6,
                height: 5
            }
        );
        let b = panel("query = 'x'\nwarn_below = 99\ncritical_below = 90").unwrap();
        assert_eq!(
            *b.list[0].rows[0].panels[0].layout.steps,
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
