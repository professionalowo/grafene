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

type Labels = BTreeMap<String, String>;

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
    value: Option<(f64, Value)>,
    /// Bei /query_range
    #[serde(default)]
    values: Vec<(f64, Value)>,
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

/// Setzt Labels fuer {{name}} ein. Unbekannte Platzhalter bleiben stehen
fn legend(template: &str, labels: &Labels) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((text, tail)) = rest.split_once("{{")
        && let Some((key, tail)) = tail.split_once("}}")
    {
        out.push_str(text);
        match labels.get(key) {
            Some(value) => out.push_str(value),
            None => out.extend(["{{", key, "}}"]),
        }
        rest = tail;
    }
    out + rest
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

    pub async fn board(&self, def: &boards::Board, containers: &[String], range: u32) -> Board {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let grid = grid(now, range);
        let rows = join_all(def.rows.iter().map(|row| async move {
            let panels = join_all(
                row.panels
                    .iter()
                    .map(|p| self.panel(p, containers, now, grid)),
            )
            .await;
            Row {
                title: row.title.clone(),
                panels: panels.into(),
            }
        }))
        .await;
        Board {
            uid: def.uid.clone(),
            grid,
            rows: rows.into(),
            config_error: None,
            editable: false,
        }
    }

    async fn panel(
        &self,
        def: &boards::Panel,
        containers: &[String],
        now: i64,
        grid: Grid,
    ) -> Panel {
        let data = self
            .data(def, containers, now, grid)
            .await
            .unwrap_or_else(|error| {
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

    async fn data(
        &self,
        def: &boards::Panel,
        containers: &[String],
        now: i64,
        grid: Grid,
    ) -> Result<Data, String> {
        let want_now = def.kind != Kind::Chart;
        let want_series = matches!(def.kind, Kind::Chart | Kind::Stat);
        // Wie $__rate_interval bei Grafana: mindestens vier Messungen
        let window = (grid.step + SCRAPE_INTERVAL).max(4 * SCRAPE_INTERVAL);

        let results = try_join_all(def.queries.iter().enumerate().map(|(i, q)| async move {
            let template = &q.legend;
            let query = q.query.replace("$rate", &format!("{window}s"));
            let instant = async {
                if !want_now {
                    return Ok(Box::default());
                }
                self.get("query", &[("query", &query), ("time", &now.to_string())])
                    .await
            };
            let range = async {
                if !want_series {
                    return Ok(Box::default());
                }
                let end = grid.start + (grid.len as i64 - 1) * grid.step;
                self.get(
                    "query_range",
                    &[
                        ("query", &query),
                        ("start", &grid.start.to_string()),
                        ("end", &end.to_string()),
                        ("step", &grid.step.to_string()),
                    ],
                )
                .await
            };
            let (instant, range) = try_join(instant, range).await?;
            let current = instant.iter().filter_map(|s| {
                Some(Reading {
                    name: legend(template, &s.metric),
                    value: s.value.as_ref()?.1.0?,
                })
            });
            let mut series: Vec<_> = range
                .iter()
                .map(|s| Series {
                    name: legend(template, &s.metric),
                    query: i,
                    points: points(s, grid),
                    ..Series::default()
                })
                .collect();
            series.sort_by(|a, b| a.name.cmp(&b.name));
            // Mehrere Kurven in derselben Farbe waeren nicht zu unterscheiden
            let color = q.color.filter(|_| series.len() == 1);
            for s in &mut series {
                if let Some(color) = def.colors.get(&s.name).copied().or(color) {
                    s.color = color;
                    s.fixed = true;
                }
            }
            Ok::<_, String>((current.collect::<Vec<_>>(), series))
        }))
        .await?;

        let (mut current, mut series) = (vec![], vec![]);
        for (c, s) in results {
            current.extend(c);
            series.extend(s);
        }
        if def.kind == Kind::State {
            current.sort_by(|a: &Reading, b| a.name.cmp(&b.name));
        }
        if def.by_container {
            series = fold_containers(series, containers, grid.len);
        } else {
            assign_colors(&mut series);
        }
        Ok(Data {
            now: current.into(),
            series,
            error: None,
        })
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

fn points(sample: &Sample, grid: Grid) -> Box<[Option<f64>]> {
    let mut points = vec![None; grid.len].into_boxed_slice();
    for (time, value) in &sample.values {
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
        let values: Vec<(f64, Value)> = serde_json::from_str(json).unwrap();
        let values: Vec<_> = values.into_iter().map(|(_, v)| v.0).collect();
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
            let end = g.start + (g.len as i64 - 1) * g.step;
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
        let labels = Labels::from([
            ("port".into(), "22".into()),
            ("protokoll".into(), "TCP".into()),
        ]);
        assert_eq!(
            legend("Port {{port}} {{protokoll}}", &labels),
            "Port 22 TCP"
        );
        for (template, text) in [
            ("", ""),
            ("CPU", "CPU"),
            ("{{port}}", "22"),
            ("{{fehlt}}/{{port}}", "{{fehlt}}/22"),
            ("{{port}} {{offen", "22 {{offen"),
        ] {
            assert_eq!(legend(template, &labels), text);
        }
        // Eingesetzte Werte sind selbst keine Vorlage
        let labels = Labels::from([("a".into(), "{{b}}".into()), ("b".into(), "x".into())]);
        assert_eq!(legend("{{a}}", &labels), "{{b}}");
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
