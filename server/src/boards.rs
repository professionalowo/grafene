//! Liest die Dashboards aus einer TOML-Datei. Das Format ist in dashboards.toml beschrieben.
use grafene_shared::{Color, Kind, Level, Recolor, Rename, Size, Step, Target, Unit};
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};
use toml_edit::{DocumentMut, ImDocument, InlineTable, Item, Value};

/// Gilt, wenn in der Config keine eigene Datei angegeben ist
const BUILT_IN: &str = include_str!("../../dashboards.toml");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boards {
    /// Container mit fester Farbe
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

/// Name eines Docker-Containers. Nur erlaubte Zeichen, weil er in die Abfragen eingesetzt wird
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

/// Texte liegen als Arc<str> oder Box<str> vor, weil sie sich nach dem Laden nicht mehr aendern.
/// Arc, wo die Antwort an den Browser denselben Text mitbenutzt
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

impl Panel {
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
        // Mehr als drei Stufen gibt es nicht
        let mut steps = Vec::with_capacity(3);
        if below {
            // Von unten nach oben: rot, gelb, gruen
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

    /// Bringt `query` und `queries` auf eine Form und prueft alles, was TOML allein nicht prueft
    fn prepare(&mut self, containers: &str) -> Result<(), &'static str> {
        self.collect_queries()?;
        for q in &mut self.queries {
            if q.query.contains("$containers") {
                q.query = q.query.replace("$containers", containers).into();
            }
        }
        self.check_colors()?;
        self.check_limits()?;
        let Size { width, height } = self.size();
        if !(1..=24).contains(&width) || !(1..=40).contains(&height) {
            return Err("w muss 1-24 sein und h 1-40");
        }
        if matches!((self.min, self.max), (Some(min), Some(max)) if min >= max) {
            return Err("min muss kleiner sein als max");
        }
        Ok(())
    }

    fn collect_queries(&mut self) -> Result<(), &'static str> {
        match (self.query.take(), self.queries.is_empty()) {
            (Some(query), true) => self.queries.push(Query {
                query,
                legend: self.legend.take().unwrap_or_default(),
                color: self.color.take(),
            }),
            (None, false) if self.legend.is_none() && self.color.is_none() => {}
            (None, false) => {
                return Err("legend und color gehoeren bei queries in die einzelnen Eintraege");
            }
            (Some(_), false) => return Err("entweder query oder queries angeben, nicht beides"),
            (None, true) => return Err("query fehlt"),
        }
        Ok(())
    }

    fn check_colors(&self) -> Result<(), &'static str> {
        let colored = !self.colors.is_empty() || self.queries.iter().any(|q| q.color.is_some());
        let allowed = !self.by_container && matches!(self.kind, Kind::Chart | Kind::Stat);
        if colored && !allowed {
            return Err(
                "color und colors gehen nur bei chart und stat, und nicht mit by_container",
            );
        }
        Ok(())
    }

    fn check_limits(&self) -> Result<(), &'static str> {
        let above = [self.warn, self.critical];
        let below = [self.warn_below, self.critical_below];
        // TOML kennt nan und inf, JSON nicht: Der Browser koennte das Dashboard nicht lesen
        if above.iter().chain(&below).flatten().any(|v| !v.is_finite()) {
            return Err("warn und critical muessen normale Zahlen sein");
        }
        if above.iter().any(Option::is_some) && below.iter().any(Option::is_some) {
            return Err("warn/critical und warn_below/critical_below nicht mischen");
        }
        if self.steps().windows(2).any(|s| s[0].from >= s[1].from) {
            return Err("critical muss strenger sein als warn");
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
    let names: Vec<_> = boards.containers.iter().map(Container::name).collect();
    let containers = names.join("|");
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
        if !uids.insert(uid.clone()) {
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

/// Die Datei vor einer Aenderung, zum Nachschlagen
fn parse_current(text: &str) -> Result<Boards, String> {
    parse(text).map_err(|e| format!("dashboards.toml ist fehlerhaft: {e}"))
}

/// Dieselbe Datei zum Bearbeiten, mit allen Kommentaren und Abstaenden
fn parse_document(text: &str) -> Result<DocumentMut, String> {
    // Anders als text.parse() ohne vorher den ganzen Text zu kopieren
    let doc = ImDocument::parse(text).map_err(|e| e.to_string())?;
    Ok(doc.into_mut())
}

/// Die Stelle in der Datei, `board` ist der Platz des Dashboards
fn find(doc: &mut DocumentMut, board: usize, target: Target) -> Option<&mut Item> {
    let board = doc.get_mut("dashboard")?.get_mut(board)?;
    match target {
        Target::Dashboard => Some(board),
        Target::Row(row) => board.get_mut("row")?.get_mut(row),
        Target::Panel { row, index } => {
            let row = board.get_mut("row")?.get_mut(row)?;
            row.get_mut("panel")?.get_mut(index)
        }
    }
}

/// Ersetzt nur den Wert. Leerzeichen und Kommentare drumherum (Decor) bleiben
fn set_value(value: &mut Value, new: &str) {
    let decor = value.decor().clone();
    *value = new.into();
    *value.decor_mut() = decor;
}

/// Setzt oder entfernt (None) einen Eintrag, ohne den Rest der Tabelle anzufassen
fn set_entry(table: &mut Item, key: &str, value: Option<&str>) -> Option<()> {
    let entries = table.as_table_like_mut()?;
    match (value, entries.get_mut(key).and_then(Item::as_value_mut)) {
        (Some(new), Some(old)) => set_value(old, new),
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

/// Ersetzt nur den Titel, der Rest der Datei bleibt Zeichen fuer Zeichen gleich
fn set_title(text: &str, uid: &str, change: &Rename) -> Result<String, String> {
    let title = change.new.trim();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err("Der Name muss 1 bis 100 Zeichen lang sein".into());
    }
    let board = parse_current(text)?.position(uid).ok_or(CHANGED)?;
    let mut doc = parse_document(text)?;
    let value = find(&mut doc, board, change.target)
        .and_then(|i| i.get_mut("title")?.as_value_mut())
        .filter(|v| v.as_str() == Some(&change.old))
        .ok_or(CHANGED)?;
    set_value(value, title);
    Ok(doc.to_string())
}

/// Aendert die Farbe einer Kurve. Wo sie steht, haengt von der Art der Abfrage ab
fn set_color(text: &str, uid: &str, change: &Recolor) -> Result<String, String> {
    let boards = parse_current(text)?;
    let board = boards.position(uid).ok_or(CHANGED)?;
    let panel = boards.list[board]
        .rows
        .get(change.row)
        .and_then(|r| r.panels.get(change.index))
        .filter(|p| *p.title == *change.title)
        .ok_or(CHANGED)?;
    let mut doc = parse_document(text)?;
    if panel.by_container {
        swap_containers(&mut doc, &boards.containers, change)?;
    } else if matches!(panel.kind, Kind::Chart | Kind::Stat) {
        let query = panel.queries.get(change.query).ok_or(CHANGED)?;
        let target = Target::Panel {
            row: change.row,
            index: change.index,
        };
        find(&mut doc, board, target)
            .and_then(|item| set_series_color(item, query, change))
            .ok_or(CHANGED)?;
    } else {
        return Err("Farben gibt es nur bei Verläufen".into());
    }
    let new = doc.to_string();
    parse(&new).map_err(|e| format!("Die Änderung wäre ungültig: {e}"))?;
    Ok(new)
}

/// Der Platz in der Liste ist die Farbe: mit dem bisherigen Besitzer tauschen
fn swap_containers(
    doc: &mut DocumentMut,
    containers: &[Container],
    change: &Recolor,
) -> Result<(), &'static str> {
    let from = containers
        .iter()
        .position(|c| c.name() == change.series)
        .ok_or("Nur Container aus der Liste containers haben eine eigene Farbe")?;
    let to = Color::auto()
        .position(|color| Some(color) == change.color)
        .filter(|to| *to < containers.len())
        .ok_or("Diese Farbe ist erst frei, wenn mehr Container in der Liste stehen")?;
    let items = doc["containers"].as_array_mut().ok_or(CHANGED)?;
    for (place, container) in [(from, &containers[to]), (to, &containers[from])] {
        set_value(items.get_mut(place).ok_or(CHANGED)?, container.name());
    }
    Ok(())
}

fn set_series_color(panel: &mut Item, query: &Query, change: &Recolor) -> Option<()> {
    let color = change.color.map(Color::name);
    if query.legend.contains("{{") {
        // Die Abfrage kann mehrere Kurven liefern, deshalb nach Beschriftung
        if panel.get("colors").is_none() {
            panel["colors"] = toml_edit::value(InlineTable::new());
        }
        let colors = &mut panel["colors"];
        set_entry(colors, &change.series, color)?;
        if colors.as_table_like()?.is_empty() {
            set_entry(panel, "colors", None)?;
        }
        return Some(());
    }
    if panel.get("queries").is_none() {
        return set_entry(panel, "color", color);
    }
    match panel.get_mut("queries")?.get_mut(change.query)? {
        // Eintraege in [...] sind Werte, bei [[...]] eigene Tabellen
        query @ (Item::Value(_) | Item::Table(_)) => set_entry(query, "color", color),
        _ => None,
    }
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
    /// None, wenn die Datei beim naechsten Mal auf jeden Fall gelesen werden soll
    stamp: Option<Stamp>,
    current: Current,
}

/// Zeigt eine Aenderung an der Datei, ohne sie zu lesen
#[derive(PartialEq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

impl Stamp {
    fn of(path: &Path) -> std::io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        Ok(Self {
            modified: meta.modified()?,
            len: meta.len(),
        })
    }
}

/// Aktuelle Dashboards und, falls die Datei gerade kaputt ist, der Grund
#[derive(Clone)]
pub struct Current {
    pub boards: Arc<Boards>,
    pub error: Option<String>,
}

impl State {
    fn reload(&mut self, path: &Path) {
        // Vor dem Lesen: Aendert sich die Datei dazwischen, wird sie beim naechsten Mal neu gelesen
        let stamp = Stamp::of(path);
        if let Ok(stamp) = &stamp
            && self.stamp.as_ref() == Some(stamp)
        {
            return;
        }
        let text = match stamp.and_then(|stamp| {
            self.stamp = Some(stamp);
            std::fs::read_to_string(path)
        }) {
            Ok(text) => text,
            Err(e) => {
                self.stamp = None;
                self.current.error = Some(format!("{}: {e}", path.display()));
                return;
            }
        };
        match parse(&text) {
            Ok(boards) => {
                println!("{} neu geladen", path.display());
                self.current = Current {
                    boards: Arc::new(boards),
                    error: None,
                };
            }
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                self.current.error = Some(e);
            }
        }
    }
}

impl Store {
    pub fn open(path: Option<PathBuf>) -> Result<Self, String> {
        let stamp = path.as_deref().and_then(|p| Stamp::of(p).ok());
        let text = match &path {
            Some(p) => std::fs::read_to_string(p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .into(),
            None => Cow::Borrowed(BUILT_IN),
        };
        let boards = parse(&text).map_err(|e| match &path {
            Some(p) => format!("{}: {e}", p.display()),
            None => e,
        })?;
        Ok(Self {
            path,
            state: Mutex::new(State {
                stamp,
                current: Current {
                    boards: Arc::new(boards),
                    error: None,
                },
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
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
        let _state = self.lock();
        let failed = |e: std::io::Error| {
            eprintln!("{}: {e}", path.display());
            format!("dashboards.toml lässt sich nicht speichern: {e}")
        };
        let text = std::fs::read_to_string(path).map_err(failed)?;
        replace(path, &change(&text)?).map_err(failed)
    }

    /// Liest die Datei neu ein, wenn sie sich geaendert hat
    pub fn get(&self) -> Current {
        let mut state = self.lock();
        if let Some(path) = &self.path {
            state.reload(path);
        }
        state.current.clone()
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
    fn containernamen() {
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
                .contains("kein gueltiger Containername")
        );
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
            &*parse(&new).unwrap().list[0].rows[0].panels[0].title,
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
        let old = store.get().boards.list[0].rows[0].panels[1].title.clone();
        let change = Rename {
            target: Target::Panel { row: 0, index: 1 },
            old: old.to_string(),
            new: "Umbenannt".into(),
        };
        store.rename("uebersicht", &change).unwrap();
        let Current { boards, error } = store.get();
        assert!(*boards.list[0].rows[0].panels[1].title == *"Umbenannt" && error.is_none());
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
        let Current { boards, error } = store.get();
        assert!(boards.list.len() == 5 && error.is_some());
        std::fs::write(&path, BUILT_IN.replacen("title = \"", "title = \"Neu", 1)).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_none());
        std::fs::remove_file(&path).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_some());
    }
}
