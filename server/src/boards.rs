//! Liest die Dashboards aus einer TOML-Datei. Das Format ist in dashboards.toml beschrieben.
use grafene_shared::{Color, Kind, Level, Recolor, Rename, Target, Unit};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Gilt, wenn in der Config keine eigene Datei angegeben ist
const BUILT_IN: &str = include_str!("../../dashboards.toml");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boards {
    /// Container mit fester Farbe
    #[serde(default)]
    pub containers: Vec<String>,
    #[serde(rename = "dashboard")]
    pub list: Vec<Board>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub uid: String,
    pub title: String,
    #[serde(rename = "row")]
    pub rows: Vec<Row>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub title: String,
    #[serde(rename = "panel")]
    pub panels: Vec<Panel>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub title: String,
    #[serde(default)]
    pub desc: String,
    query: Option<String>,
    legend: Option<String>,
    color: Option<Color>,
    /// Nach dem Laden immer gefuellt, auch wenn in der Datei nur `query` steht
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
    /// Farbe nach Beschriftung, fuer Abfragen mit mehreren Kurven
    #[serde(default)]
    pub colors: HashMap<String, Color>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub query: String,
    #[serde(default)]
    pub legend: String,
    pub color: Option<Color>,
}

impl Panel {
    /// Breite und Hoehe
    pub fn size(&self) -> (u8, u8) {
        let (w, h) = match self.kind {
            Kind::Stat => (6, 5),
            Kind::State => (24, 4),
            Kind::Gauge => (4, 6),
            Kind::Bars | Kind::Chart => (12, 8),
        };
        (self.w.unwrap_or(w), self.h.unwrap_or(h))
    }

    pub fn steps(&self) -> Box<[(f64, Level)]> {
        let mut steps = vec![];
        if self.warn_below.is_some() || self.critical_below.is_some() {
            // Von unten nach oben: rot, gelb, gruen
            let mut from = f64::MIN;
            for (limit, level) in [
                (self.critical_below, Level::Critical),
                (self.warn_below, Level::Warn),
            ] {
                if let Some(limit) = limit {
                    steps.push((from, level));
                    from = limit;
                }
            }
            steps.push((from, Level::Good));
        } else if self.warn.is_some() || self.critical.is_some() {
            steps.push((f64::MIN, Level::Good));
            steps.extend(self.warn.map(|v| (v, Level::Warn)));
            steps.extend(self.critical.map(|v| (v, Level::Critical)));
        }
        steps.into_boxed_slice()
    }

    fn prepare(&mut self, containers: &str) -> Result<(), &'static str> {
        match (self.query.take(), self.queries.is_empty()) {
            (Some(query), true) => {
                self.queries.push(Query {
                    query,
                    legend: self.legend.take().unwrap_or_default(),
                    color: self.color.take(),
                });
            }
            (None, false) if self.legend.is_none() && self.color.is_none() => {}
            (None, false) => {
                return Err("legend und color gehoeren bei queries in die einzelnen Eintraege");
            }
            (Some(_), false) => return Err("entweder query oder queries angeben, nicht beides"),
            (None, true) => return Err("query fehlt"),
        }
        for q in &mut self.queries {
            q.query = q.query.replace("$containers", containers);
        }
        if (!self.colors.is_empty() || self.queries.iter().any(|q| q.color.is_some()))
            && (self.by_container || !matches!(self.kind, Kind::Chart | Kind::Stat))
        {
            return Err(
                "color und colors gehen nur bei chart und stat, und nicht mit by_container",
            );
        }
        let limits = [
            self.warn,
            self.critical,
            self.warn_below,
            self.critical_below,
        ];
        // TOML kennt nan und inf, JSON nicht: Der Browser koennte das Dashboard nicht lesen
        if limits.iter().flatten().any(|v| !v.is_finite()) {
            return Err("warn und critical muessen normale Zahlen sein");
        }
        let above = self.warn.is_some() || self.critical.is_some();
        let below = self.warn_below.is_some() || self.critical_below.is_some();
        if above && below {
            return Err("warn/critical und warn_below/critical_below nicht mischen");
        }
        if self.steps().windows(2).any(|s| s[0].0 >= s[1].0) {
            return Err("critical muss strenger sein als warn");
        }
        let (w, h) = self.size();
        if !(1..=24).contains(&w) || !(1..=40).contains(&h) {
            return Err("w muss 1-24 sein und h 1-40");
        }
        if matches!((self.min, self.max), (Some(min), Some(max)) if min >= max) {
            return Err("min muss kleiner sein als max");
        }
        Ok(())
    }
}

fn parse(text: &str) -> Result<Boards, String> {
    let mut boards: Boards = toml::from_str(text).map_err(|e| e.to_string())?;
    if boards.list.is_empty() {
        return Err("kein Dashboard angelegt".into());
    }
    if boards.containers.len() > 8 {
        return Err("containers: hoechstens 8, mehr Farben sind nicht unterscheidbar".into());
    }
    let containers = boards.containers.join("|");
    let mut uids = HashSet::new();
    for board in &mut boards.list {
        let uid = &board.uid;
        if uid.is_empty()
            || !uid
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(format!("uid \"{uid}\": nur a-z, 0-9, - und _ erlaubt"));
        }
        if !uids.insert(uid.as_str()) {
            return Err(format!("uid \"{uid}\" ist doppelt"));
        }
        for panel in board.rows.iter_mut().flat_map(|r| &mut r.panels) {
            panel
                .prepare(&containers)
                .map_err(|e| format!("Dashboard \"{uid}\", Panel \"{}\": {e}", panel.title))?;
        }
    }
    Ok(boards)
}

const CHANGED: &str = "Der Eintrag wurde inzwischen geändert, bitte die Seite neu laden";

/// Ersetzt nur den Titel, der Rest der Datei bleibt Zeichen fuer Zeichen gleich
fn set_title(text: &str, uid: &str, change: &Rename) -> Result<String, String> {
    let title = change.new.trim();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err("Der Name muss 1 bis 100 Zeichen lang sein".into());
    }
    let boards = parse(text).map_err(|e| format!("dashboards.toml ist fehlerhaft: {e}"))?;
    let board = boards
        .list
        .iter()
        .position(|b| b.uid == uid)
        .ok_or(CHANGED)?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let place = doc.get_mut("dashboard").and_then(|i| {
        let board = i.get_mut(board)?;
        match change.target {
            Target::Dashboard => Some(board),
            Target::Row(row) => board.get_mut("row")?.get_mut(row),
            Target::Panel { row, index } => {
                let row = board.get_mut("row")?.get_mut(row)?;
                row.get_mut("panel")?.get_mut(index)
            }
        }
    });
    let value = place
        .and_then(|i| i.get_mut("title")?.as_value_mut())
        .filter(|v| v.as_str() == Some(&change.old))
        .ok_or(CHANGED)?;
    // Decor sind Leerzeichen und Kommentare um den Wert
    let decor = value.decor().clone();
    *value = title.into();
    *value.decor_mut() = decor;
    Ok(doc.to_string())
}

/// Setzt oder entfernt (None) einen Eintrag, ohne den Rest der Tabelle anzufassen
fn set_entry(table: &mut toml_edit::Item, key: &str, value: Option<&str>) -> Option<()> {
    let entries = table.as_table_like_mut()?;
    match (value, entries.get_mut(key).and_then(|i| i.as_value_mut())) {
        (Some(new), Some(old)) => {
            let decor = old.decor().clone();
            *old = new.into();
            *old.decor_mut() = decor;
        }
        (Some(new), None) => {
            entries.insert(key, toml_edit::value(new));
        }
        (None, _) => {
            entries.remove(key);
        }
    }
    // Abstaende um die Klammern und Kommas geradeziehen
    if let Some(inline) = table.as_inline_table_mut() {
        inline.fmt();
    }
    Some(())
}

/// Aendert die Farbe einer Kurve. Wo sie steht, haengt von der Art der Abfrage ab
fn set_color(text: &str, uid: &str, change: &Recolor) -> Result<String, String> {
    let boards = parse(text).map_err(|e| format!("dashboards.toml ist fehlerhaft: {e}"))?;
    let (board, def) = boards
        .list
        .iter()
        .enumerate()
        .find(|(_, b)| b.uid == uid)
        .ok_or(CHANGED)?;
    let panel = def
        .rows
        .get(change.row)
        .and_then(|r| r.panels.get(change.index))
        .filter(|p| p.title == change.title)
        .ok_or(CHANGED)?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;

    if panel.by_container {
        // Der Platz in der Liste ist die Farbe: mit dem bisherigen Besitzer tauschen
        let list = &boards.containers;
        let from = list
            .iter()
            .position(|c| *c == change.series)
            .ok_or("Nur Container aus der Liste containers haben eine eigene Farbe")?;
        let to = Color::auto()
            .position(|c| Some(c) == change.color)
            .filter(|to| *to < list.len())
            .ok_or("Diese Farbe ist erst frei, wenn mehr Container in der Liste stehen")?;
        let items = doc["containers"].as_array_mut().ok_or(CHANGED)?;
        for (place, name) in [(from, &list[to]), (to, &list[from])] {
            let item = items.get_mut(place).ok_or(CHANGED)?;
            let decor = item.decor().clone();
            *item = name.as_str().into();
            *item.decor_mut() = decor;
        }
        return Ok(doc.to_string());
    }

    if !matches!(panel.kind, Kind::Chart | Kind::Stat) {
        return Err("Farben gibt es nur bei Verläufen".into());
    }
    let query = panel.queries.get(change.query).ok_or(CHANGED)?;
    let color = change.color.map(Color::name);
    let item = doc
        .get_mut("dashboard")
        .and_then(|i| i.get_mut(board)?.get_mut("row"))
        .and_then(|i| i.get_mut(change.row)?.get_mut("panel"))
        .and_then(|i| i.get_mut(change.index))
        .ok_or(CHANGED)?;
    let done = if query.legend.contains("{{") {
        // Die Abfrage kann mehrere Kurven liefern, deshalb nach Beschriftung
        if item.get("colors").is_none() {
            item["colors"] = toml_edit::value(toml_edit::InlineTable::new());
        }
        let done = set_entry(&mut item["colors"], &change.series, color);
        if item["colors"].as_table_like().is_some_and(|t| t.is_empty()) {
            set_entry(item, "colors", None);
        }
        done
    } else if item.get("queries").is_some() {
        item.get_mut("queries")
            .and_then(|q| q.get_mut(change.query))
            .and_then(|q| match q {
                // Eintraege in [...] sind Werte, bei [[...]] eigene Tabellen
                toml_edit::Item::Value(_) | toml_edit::Item::Table(_) => {
                    set_entry(q, "color", color)
                }
                _ => None,
            })
    } else {
        set_entry(item, "color", color)
    };
    done.ok_or(CHANGED)?;
    let new = doc.to_string();
    parse(&new).map_err(|e| format!("Die Änderung wäre ungültig: {e}"))?;
    Ok(new)
}

/// Erst daneben schreiben, dann ersetzen: So ist die Datei nie halb geschrieben
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    // Bei einem Symlink das Ziel ersetzen, nicht den Link
    let path = path.canonicalize()?;
    let temp = path.with_extension("toml.neu");
    let write = || {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.set_permissions(std::fs::metadata(&path)?.permissions())?;
        file.sync_all()
    };
    let result = write().and_then(|()| std::fs::rename(&temp, &path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Haelt den letzten gueltigen Stand und liest die Datei neu ein, wenn sie sich geaendert hat
pub struct Store {
    path: Option<PathBuf>,
    state: Mutex<State>,
}

struct State {
    text: String,
    boards: Arc<Boards>,
    error: Option<String>,
}

impl Store {
    pub fn open(path: Option<PathBuf>) -> Result<Self, String> {
        let text = match &path {
            Some(p) => std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
            None => BUILT_IN.to_owned(),
        };
        let boards = parse(&text).map_err(|e| match &path {
            Some(p) => format!("{}: {e}", p.display()),
            None => e,
        })?;
        Ok(Self {
            path,
            state: Mutex::new(State {
                text,
                boards: Arc::new(boards),
                error: None,
            }),
        })
    }

    pub const fn editable(&self) -> bool {
        self.path.is_some()
    }

    pub fn rename(&self, uid: &str, change: &Rename) -> Result<(), String> {
        self.edit(|text| set_title(text, uid, change))
    }

    pub fn recolor(&self, uid: &str, change: &Recolor) -> Result<(), String> {
        self.edit(|text| set_color(text, uid, change))
    }

    fn edit(&self, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or("Die eingebauten Dashboards lassen sich nicht ändern")?;
        // Gesperrt bis zum Schluss, damit sich zwei Aenderungen nicht ueberschreiben
        let _state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let failed = |e: std::io::Error| {
            eprintln!("{}: {e}", path.display());
            format!("dashboards.toml lässt sich nicht speichern: {e}")
        };
        let text = std::fs::read_to_string(path).map_err(failed)?;
        replace(path, &change(&text)?).map_err(failed)
    }

    /// Aktuelle Dashboards und, falls die Datei gerade kaputt ist, der Grund
    pub fn get(&self) -> (Arc<Boards>, Option<String>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = &self.path {
            match std::fs::read_to_string(path) {
                Ok(text) if text == state.text => {}
                Ok(text) => {
                    match parse(&text) {
                        Ok(boards) => {
                            println!("{} neu geladen", path.display());
                            state.boards = Arc::new(boards);
                            state.error = None;
                        }
                        Err(e) => {
                            eprintln!("{}: {e}", path.display());
                            state.error = Some(e);
                        }
                    }
                    state.text = text;
                }
                Err(e) => {
                    // Text vergessen, damit die Datei nach ihrer Rueckkehr sicher neu gelesen wird
                    state.text.clear();
                    state.error = Some(format!("{}: {e}", path.display()));
                }
            }
        }
        (state.boards.clone(), state.error.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(fields: &str) -> Result<Boards, String> {
        parse(&format!(
            "containers = ['a', 'b']\n[[dashboard]]\nuid = 'x'\ntitle = 'X'\n[[dashboard.row]]\ntitle = 'R'\n[[dashboard.row.panel]]\ntype = 'stat'\ntitle = 'P'\n{fields}"
        ))
    }

    #[test]
    fn mitgelieferte_datei_ist_gueltig() {
        assert_eq!(parse(BUILT_IN).unwrap().list.len(), 5);
    }

    #[test]
    fn felder() {
        let b = panel("query = 'x{name=~\"$containers\"}'\nwarn_below = 600").unwrap();
        let p = &b.list[0].rows[0].panels[0];
        assert_eq!(p.queries[0].query, "x{name=~\"a|b\"}");
        assert_eq!(*p.steps(), [(f64::MIN, Level::Warn), (600.0, Level::Good)]);
        assert_eq!(p.size(), (6, 5));
        let b = panel("query = 'x'\nwarn_below = 99\ncritical_below = 90").unwrap();
        assert_eq!(
            *b.list[0].rows[0].panels[0].steps(),
            [
                (f64::MIN, Level::Critical),
                (90.0, Level::Warn),
                (99.0, Level::Good)
            ]
        );
    }

    #[test]
    fn fehler_werden_gemeldet() {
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
            ("query = 'x'\nfarbe = 'rot'", "farbe"),
            ("query = 'x'\nunit = 'liter'", "liter"),
        ] {
            let error = panel(fields).unwrap_err();
            assert!(error.contains(part), "{fields}: {error}");
        }
    }

    #[test]
    fn umbenennen() {
        let text = "# oben\n[[dashboard]]\nuid = 'x'\ntitle = 'X'\n[[dashboard.row]]\ntitle = 'R'\n[[dashboard.row.panel]]\ntype  = 'stat'\ntitle = 'P' # Kommentar\nquery = 'q'\n";
        let change = |old: &str, new: &str| Rename {
            target: Target::Panel { row: 0, index: 0 },
            old: old.into(),
            new: new.into(),
        };
        let new = set_title(text, "x", &change("P", " CPU \"neu\" ")).unwrap();
        assert_eq!(
            parse(&new).unwrap().list[0].rows[0].panels[0].title,
            "CPU \"neu\""
        );
        // Alle anderen Zeilen unveraendert, der Kommentar bleibt stehen
        let changed: Vec<_> = text
            .lines()
            .zip(new.lines())
            .filter(|(a, b)| a != b)
            .collect();
        assert!(changed.len() == 1 && changed[0].1.ends_with(" # Kommentar"));
        assert_eq!(text.lines().count(), new.lines().count());

        for (target, old, line) in [(Target::Dashboard, "X", 3), (Target::Row(0), "R", 5)] {
            let c = Rename {
                target,
                ..change(old, "Neu")
            };
            let new = set_title(text, "x", &c).unwrap();
            for (i, (a, b)) in text.lines().zip(new.lines()).enumerate() {
                assert_eq!(a != b, i == line, "{b}");
            }
        }

        for (uid, c) in [
            ("x", change("Alt", "Neu")),
            ("y", change("P", "Neu")),
            ("x", change("P", "  ")),
            ("x", change("P", "a\nb")),
            (
                "x",
                Rename {
                    target: Target::Panel { row: 0, index: 1 },
                    ..change("P", "Neu")
                },
            ),
        ] {
            assert!(set_title(text, uid, &c).is_err());
        }
        assert!(
            Store::open(None)
                .unwrap()
                .rename("dns", &change("Pi-hole", "Neu"))
                .is_err()
        );
    }

    #[test]
    fn umfaerben() {
        let text = r#"containers = ["a", "b"] # Liste
[[dashboard]]
uid = "x"
title = "X"
[[dashboard.row]]
title = "R"
[[dashboard.row.panel]]
type = "chart"
title = "Viele"
queries = [
  { legend = "eins", query = 'q1' }, # erste
  { legend = "zwei", color = "red", query = 'q2' },
]
[[dashboard.row.panel]]
type = "chart"
title = "Namen"
query = 'q'
legend = "{{name}}"
[[dashboard.row.panel]]
type = "stat"
title = "Zahl"
query = 'q'
[[dashboard.row.panel]]
type = "chart"
title = "Container"
query = 'q'
legend = "{{name}}"
by_container = true
"#;
        let titles = ["Viele", "Namen", "Zahl", "Container"];
        let set = |text: &str, index: usize, query, series: &str, color| {
            let change = Recolor {
                row: 0,
                index,
                title: titles[index].into(),
                query,
                series: series.into(),
                color,
            };
            set_color(text, "x", &change)
        };
        let green = Some(Color::Green);
        for (index, query, series, color, old, new) in [
            (
                0,
                0,
                "eins",
                green,
                "query = 'q1' }",
                "query = 'q1', color = \"green\" }",
            ),
            (0, 1, "zwei", green, "color = \"red\"", "color = \"green\""),
            (0, 1, "zwei", None, "color = \"red\", ", ""),
            (
                2,
                0,
                "",
                green,
                "\"Zahl\"\nquery = 'q'\n",
                "\"Zahl\"\nquery = 'q'\ncolor = \"green\"\n",
            ),
            (
                3,
                0,
                "a",
                Some(Color::Orange),
                "[\"a\", \"b\"]",
                "[\"b\", \"a\"]",
            ),
        ] {
            assert_eq!(
                set(text, index, query, series, color).unwrap(),
                text.replacen(old, new, 1)
            );
        }
        // Kurven mit Label als Name: Farbe nach Name, und spurlos wieder weg
        let one = set(text, 1, 0, "Pi-hole (24 h)", green).unwrap();
        assert!(
            one.contains("legend = \"{{name}}\"\ncolors = { \"Pi-hole (24 h)\" = \"green\" }\n"),
            "{one}"
        );
        let two = set(&one, 1, 0, "b", Some(Color::Gray)).unwrap();
        assert_eq!(
            parse(&two).unwrap().list[0].rows[0].panels[1].colors["b"],
            Color::Gray
        );
        let back = set(
            &set(&two, 1, 0, "b", None).unwrap(),
            1,
            0,
            "Pi-hole (24 h)",
            None,
        );
        assert_eq!(back.unwrap(), text);

        assert!(set(text, 3, 0, "a", Some(Color::Red)).is_err());
        assert!(set(text, 3, 0, "Übrige", green).is_err());
        assert!(set(text, 0, 7, "eins", green).is_err());
    }

    #[test]
    fn umbenennen_speichert() {
        let path = std::env::temp_dir().join(format!("grafene-name-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        let old = store.get().0.list[0].rows[0].panels[1].title.clone();
        let change = Rename {
            target: Target::Panel { row: 0, index: 1 },
            old: old.clone(),
            new: "Umbenannt".into(),
        };
        store.rename("uebersicht", &change).unwrap();
        let (boards, error) = store.get();
        assert!(boards.list[0].rows[0].panels[1].title == "Umbenannt" && error.is_none());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            saved.replacen("title = \"Umbenannt\"", &format!("title = \"{old}\""), 1),
            BUILT_IN
        );
        assert!(!path.with_extension("toml.neu").exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn neu_laden() {
        let path = std::env::temp_dir().join(format!("grafene-test-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        std::fs::write(&path, "kaputt").unwrap();
        let (boards, error) = store.get();
        assert!(boards.list.len() == 5 && error.is_some());
        std::fs::write(&path, BUILT_IN.replacen("title = \"", "title = \"Neu", 1)).unwrap();
        let (boards, error) = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_none());
        std::fs::remove_file(&path).unwrap();
        let (boards, error) = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_some());
    }
}
