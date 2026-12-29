//! Fragt Prometheus ab und fuellt die Dashboards mit Werten.
use crate::boards;
use futures_util::future::{join_all, try_join, try_join_all};
use grafene_shared::{Board, Color, Data, Grid, Kind, Panel, Reading, Row, Series};
use serde::{Deserialize, Deserializer, de::Visitor};
use std::{
    collections::BTreeMap,
    fmt,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SCRAPE_INTERVAL: i64 = 60;
const MAX_POINTS: i64 = 400;

#[derive(Clone)]
pub struct Prometheus {
    http: reqwest::Client,
    url: Arc<str>,
}

/// Worauf sich alle Abfragen eines Dashboards beziehen
#[derive(Clone, Copy)]
struct Scope<'a> {
    containers: &'a [String],
    now: i64,
    grid: Grid,
}

#[derive(Deserialize)]
struct Response {
    data: Option<ResultData>,
    error: Option<String>,
}
#[derive(Deserialize)]
struct ResultData {
    result: Box<[Sample]>,
}
#[derive(Deserialize)]
struct Sample {
    metric: Labels,
    /// Bei /query
    value: Option<Measurement>,
    /// Bei /query_range
    #[serde(default)]
    values: Box<[Measurement]>,
}

/// Kommt als Liste mit zwei Eintraegen, serde fuellt die Felder der Reihe nach
#[derive(Deserialize)]
struct Measurement {
    time: f64,
    value: Value,
}

/// Prometheus schickt Zahlen als Text. Direkt gelesen braucht nicht jeder Messpunkt einen
/// eigenen String. NaN und Inf zaehlen als "kein Wert"
#[derive(Debug, PartialEq)]
struct Value(Option<f64>);

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("eine Zahl als Text")
            }
            fn visit_str<E>(self, text: &str) -> Result<Value, E> {
                Ok(Value(text.parse().ok().filter(|v: &f64| v.is_finite())))
            }
        }
        deserializer.deserialize_str(Text)
    }
}

#[derive(Deserialize)]
struct Labels(BTreeMap<String, String>);

impl Labels {
    /// Setzt Labels fuer {{name}} ein. Unbekannte Platzhalter bleiben stehen
    fn fill(&self, template: &str) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some((text, tail)) = rest.split_once("{{")
            && let Some((key, tail)) = tail.split_once("}}")
        {
            out.push_str(text);
            match self.0.get(key) {
                Some(value) => out.push_str(value),
                None => out.extend(["{{", key, "}}"]),
            }
            rest = tail;
        }
        out + rest
    }
}

fn grid(now: i64, range: u32) -> Grid {
    let range = i64::from(range);
    // Auf ganze Abfrageintervalle gerundet, sonst springen die Kurven bei jeder Aktualisierung
    let step = (range / MAX_POINTS / SCRAPE_INTERVAL + 1) * SCRAPE_INTERVAL;
    let end = now / step * step;
    let len = range / step + 1;
    Grid {
        start: end - (len - 1) * step,
        step,
        len: len as usize,
    }
}

impl Prometheus {
    pub fn new(url: &str) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self {
            http,
            url: url.trim_end_matches('/').into(),
        })
    }

    async fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<Box<[Sample]>, String> {
        let request = self
            .http
            .get(format!("{}/api/v1/{path}", self.url))
            .query(params);
        let response = request.send().await.map_err(|e| {
            eprintln!("Prometheus: {e:?}");
            "Prometheus nicht erreichbar".to_owned()
        })?;
        let body: Response = response.json().await.map_err(|e| {
            eprintln!("Prometheus: {e:?}");
            "Unerwartete Antwort von Prometheus".to_owned()
        })?;
        match (body.data, body.error) {
            (Some(data), None) => Ok(data.result),
            (_, error) => Err(error.unwrap_or_else(|| "Leere Antwort von Prometheus".to_owned())),
        }
    }

    /// Werte zu einem Zeitpunkt
    async fn instant(&self, query: &str, now: i64) -> Result<Box<[Sample]>, String> {
        let params = [("query", query), ("time", &now.to_string())];
        self.get("query", &params).await
    }

    /// Verlauf ueber die ganze Zeitachse
    async fn range(&self, query: &str, grid: Grid) -> Result<Box<[Sample]>, String> {
        let params = [
            ("query", query),
            ("start", &grid.start.to_string()),
            ("end", &grid.end().to_string()),
            ("step", &grid.step.to_string()),
        ];
        self.get("query_range", &params).await
    }

    pub async fn board(&self, def: &boards::Board, containers: &[String], range: u32) -> Board {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let scope = Scope {
            containers,
            now,
            grid: grid(now, range),
        };
        let rows = join_all(def.rows.iter().map(|row| self.row(row, scope))).await;
        Board {
            uid: def.uid.clone(),
            grid: scope.grid,
            rows: rows.into(),
            config_error: None,
            editable: false,
        }
    }

    async fn row(&self, def: &boards::Row, scope: Scope<'_>) -> Row {
        let panels = join_all(def.panels.iter().map(|panel| self.panel(panel, scope))).await;
        Row {
            title: def.title.clone(),
            panels: panels.into(),
        }
    }

    async fn panel(&self, def: &boards::Panel, scope: Scope<'_>) -> Panel {
        let data = self.data(def, scope).await.unwrap_or_else(|error| {
            eprintln!("Panel \"{}\": {error}", def.title);
            Data {
                error: Some(error),
                ..Data::default()
            }
        });
        Panel {
            kind: def.kind,
            title: def.title.clone(),
            desc: def.desc.clone(),
            size: def.size(),
            unit: def.unit,
            decimals: def.decimals,
            min: def.min,
            max: def.max,
            steps: def.steps(),
            stacked: def.stacked,
            by_container: def.by_container,
            data,
        }
    }

    /// Fuehrt die Ergebnisse aller Abfragen eines Panels zusammen
    async fn data(&self, def: &boards::Panel, scope: Scope<'_>) -> Result<Data, String> {
        let queries = (0..def.queries.len()).map(|index| self.query(def, index, scope));
        let (mut now, mut series) = (vec![], vec![]);
        for answer in try_join_all(queries).await? {
            now.extend(answer.now);
            series.extend(answer.series);
        }
        if def.kind == Kind::State {
            now.sort_by(|a, b| a.name.cmp(&b.name));
        }
        if def.by_container {
            series = fold_containers(series, scope.containers, scope.grid.len);
        } else {
            assign_colors(&mut series);
        }
        Ok(Data {
            now: now.into(),
            series,
            error: None,
        })
    }

    /// Holt nur, was die Art des Panels braucht: aktuelle Werte, Verlauf oder beides
    async fn query(
        &self,
        def: &boards::Panel,
        index: usize,
        Scope { now, grid, .. }: Scope<'_>,
    ) -> Result<Answer, String> {
        let query = &def.queries[index];
        let text = query.query.replace("$rate", &rate_window(grid));
        let instant = async {
            match def.kind {
                Kind::Chart => Ok(Box::default()),
                _ => self.instant(&text, now).await,
            }
        };
        let range = async {
            match def.kind {
                Kind::Chart | Kind::Stat => self.range(&text, grid).await,
                _ => Ok(Box::default()),
            }
        };
        let (instant, range) = try_join(instant, range).await?;
        let mut series: Box<[_]> = range
            .iter()
            .map(|sample| Series {
                name: sample.metric.fill(&query.legend),
                query: index,
                points: points(sample, grid),
                ..Series::default()
            })
            .collect();
        series.sort_by(|a, b| a.name.cmp(&b.name));
        fix_colors(&mut series, def, query);
        Ok(Answer {
            now: readings(&instant, &query.legend),
            series,
        })
    }
}

/// Ergebnis einer einzelnen Abfrage
struct Answer {
    now: Box<[Reading]>,
    series: Box<[Series]>,
}

/// Wie $__rate_interval bei Grafana: mindestens vier Messungen
fn rate_window(grid: Grid) -> String {
    let seconds = (grid.step + SCRAPE_INTERVAL).max(4 * SCRAPE_INTERVAL);
    format!("{seconds}s")
}

fn readings(samples: &[Sample], legend: &str) -> Box<[Reading]> {
    let reading = |sample: &Sample| {
        Some(Reading {
            value: sample.value.as_ref()?.value.0?,
            name: sample.metric.fill(legend),
        })
    };
    samples.iter().filter_map(reading).collect()
}

/// Uebernimmt die Farben aus dashboards.toml
fn fix_colors(series: &mut [Series], def: &boards::Panel, query: &boards::Query) {
    // Mehrere Kurven in derselben Farbe waeren nicht zu unterscheiden
    let color = query.color.filter(|_| series.len() == 1);
    for s in series {
        if let Some(color) = def.colors.get(&s.name).copied().or(color) {
            s.color = color;
            s.fixed = true;
        }
    }
}

/// Kurven ohne feste Farbe bekommen der Reihe nach die noch freien
fn assign_colors(series: &mut [Series]) {
    let taken: Vec<_> = series.iter().filter(|s| s.fixed).map(|s| s.color).collect();
    let mut free = Color::auto().filter(|color| !taken.contains(color));
    for s in series.iter_mut().filter(|s| !s.fixed) {
        s.color = free.next().unwrap_or_default();
    }
}

/// Legt die Messwerte auf die gemeinsame Zeitachse, Luecken bleiben None
fn points(sample: &Sample, grid: Grid) -> Box<[Option<f64>]> {
    let mut points = vec![None; grid.len].into_boxed_slice();
    for Measurement { time, value } in &sample.values {
        let index = (*time as i64 - grid.start) / grid.step;
        if let Some(point) = usize::try_from(index).ok().and_then(|i| points.get_mut(i)) {
            *point = value.0;
        }
    }
    points
}

/// Feste Farbe je Dienst, alle anderen Container werden zu einer grauen Kurve addiert
fn fold_containers(series: Vec<Series>, containers: &[String], len: usize) -> Vec<Series> {
    let mut known = vec![];
    let mut rest: Option<Series> = None;
    for mut s in series {
        let mut places = containers.iter().zip(Color::auto());
        if let Some((_, color)) = places.find(|(name, _)| **name == s.name) {
            s.color = color;
            known.push(s);
            continue;
        }
        let sum = rest.get_or_insert_with(|| Series {
            name: "Übrige".to_owned(),
            points: vec![None; len].into_boxed_slice(),
            ..Series::default()
        });
        for (total, value) in sum.points.iter_mut().zip(s.points) {
            if let Some(value) = value {
                *total = Some(total.unwrap_or(0.0) + value);
            }
        }
    }
    known.sort_by_key(|s| s.color);
    known.extend(rest);
    known
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::RANGES;

    #[test]
    fn messwerte_lesen() {
        let json =
            r#"[[1, "1.5"], [2.5, "NaN"], [3, "+Inf"], [4, "-2e-3"], [5, "\u0031"], [6, ""]]"#;
        let values: Vec<Measurement> = serde_json::from_str(json).unwrap();
        assert_eq!(values[1].time, 2.5);
        let values: Vec<_> = values.into_iter().map(|m| m.value.0).collect();
        assert_eq!(
            values,
            [Some(1.5), None, None, Some(-0.002), Some(1.0), None]
        );
        assert!(serde_json::from_str::<Value>("1.5").is_err());
    }

    #[test]
    fn zeitachse() {
        for (range, _) in RANGES {
            let now = 1_798_501_909;
            let g = grid(now, range);
            let end = g.end();
            assert_eq!(g.step % SCRAPE_INTERVAL, 0);
            assert!(end <= now && now - end < g.step);
            assert!(g.len as i64 <= MAX_POINTS + 1 && g.len > 50);
        }
    }

    #[test]
    fn farben() {
        let mut series: Vec<_> = [None, Some(Color::Blue), None, Some(Color::Gray)]
            .map(|c| Series {
                color: c.unwrap_or_default(),
                fixed: c.is_some(),
                ..Series::default()
            })
            .into();
        assign_colors(&mut series);
        assert_eq!(
            series.iter().map(|s| s.color).collect::<Vec<_>>(),
            [Color::Orange, Color::Blue, Color::Teal, Color::Gray]
        );
    }

    #[test]
    fn beschriftung() {
        let labels = Labels(BTreeMap::from([
            ("port".into(), "22".into()),
            ("protokoll".into(), "TCP".into()),
        ]));
        assert_eq!(labels.fill("Port {{port}} {{protokoll}}"), "Port 22 TCP");
        for (template, text) in [
            ("", ""),
            ("CPU", "CPU"),
            ("{{port}}", "22"),
            ("{{fehlt}}/{{port}}", "{{fehlt}}/22"),
            ("{{port}} {{offen", "22 {{offen"),
        ] {
            assert_eq!(labels.fill(template), text);
        }
        // Eingesetzte Werte sind selbst keine Vorlage
        let labels = Labels(BTreeMap::from([
            ("a".into(), "{{b}}".into()),
            ("b".into(), "x".into()),
        ]));
        assert_eq!(labels.fill("{{a}}"), "{{b}}");
    }

    #[test]
    fn container_zusammenfassen() {
        let s = |name: &str, v| Series {
            name: name.into(),
            points: Box::from([v, None]),
            ..Series::default()
        };
        let out = fold_containers(
            vec![
                s("a", Some(1.0)),
                s("b", Some(2.0)),
                s("pihole", None),
                s("jellyfin", None),
            ],
            &["jellyfin".into(), "pihole".into()],
            2,
        );
        let names: Vec<_> = out.iter().map(|s| (s.name.as_str(), s.color)).collect();
        assert_eq!(
            names,
            [
                ("jellyfin", Color::Blue),
                ("pihole", Color::Orange),
                ("Übrige", Color::Gray)
            ]
        );
        assert_eq!(*out[2].points, [Some(3.0), None]);
    }
}
