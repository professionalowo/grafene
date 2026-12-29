//! Fragt Prometheus ab und fuellt die Dashboards mit Werten.
use crate::boards::{self, Container};
use futures_util::future::{join_all, try_join, try_join_all};
use grafene_shared::{Board, Color, Data, Grid, Kind, Panel, Reading, Row, Series};
use serde::{Deserialize, Deserializer, de::Visitor};
use serde_json::value::RawValue;
use std::{
    borrow::{Borrow, Cow},
    collections::BTreeMap,
    fmt,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

const SCRAPE_INTERVAL: i64 = 60;
const MAX_POINTS: i64 = 400;
/// So viele Abfragen laufen gleichzeitig. Jede braucht Platz fuer ihre Antwort, und jede offene
/// Verbindung behaelt ihren Lesepuffer
const PARALLEL: usize = 4;
/// So oft wird eine Abfrage versucht, wenn Prometheus nicht erreichbar ist
const ATTEMPTS: u32 = 3;
/// Pause nach dem ersten Versuch, danach jeweils doppelt so lang
const FIRST_PAUSE: Duration = Duration::from_millis(200);
/// So lange bleiben unbenutzte Verbindungen offen
const KEEP_OPEN: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Prometheus {
    http: reqwest::Client,
    url: Arc<str>,
    slots: Arc<Semaphore>,
}

/// Worauf sich alle Abfragen eines Dashboards beziehen
#[derive(Clone, Copy)]
struct Scope<'a> {
    containers: &'a [Container],
    now: i64,
    grid: Grid,
}

/// Alles mit 'a zeigt in den Text der Antwort, statt ihn zu kopieren
#[derive(Deserialize)]
struct Response<'a> {
    #[serde(borrow)]
    data: Option<ResultData<'a>>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct ResultData<'a> {
    #[serde(borrow)]
    result: Box<[Sample<'a>]>,
}

#[derive(Deserialize)]
struct Sample<'a> {
    #[serde(borrow)]
    metric: Labels<'a>,
    /// Bei /query
    value: Option<Measurement>,
    /// Bei /query_range eine Liste von `Measurement`, wird erst in `points` gelesen
    #[serde(borrow)]
    values: Option<&'a RawValue>,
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

/// Kopiert nur, wenn im JSON etwas maskiert ist, etwa ein Anfuehrungszeichen
#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

impl Borrow<str> for Text<'_> {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize)]
struct Labels<'a>(#[serde(borrow)] BTreeMap<Text<'a>, Text<'a>>);

impl Labels<'_> {
    /// Setzt Labels fuer {{name}} ein. Unbekannte Platzhalter bleiben stehen
    fn fill(&self, template: &str) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some((text, tail)) = rest.split_once("{{")
            && let Some((key, tail)) = tail.split_once("}}")
        {
            out.push_str(text);
            match self.0.get(key) {
                Some(value) => out.push_str(&value.0),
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

#[derive(Debug)]
enum PrometheusError {
    /// Verbindungsproblem, ein neuer Versuch kann helfen
    Unreachable,
    Timeout,
    Unexpected,
    Empty,
    Query(String),
}

impl fmt::Display for PrometheusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreachable => "Prometheus nicht erreichbar",
            Self::Timeout => "Prometheus antwortet nicht rechtzeitig",
            Self::Unexpected => "Unerwartete Antwort von Prometheus",
            Self::Empty => "Leere Antwort von Prometheus",
            Self::Query(message) => message,
        })
    }
}

impl Prometheus {
    pub fn new(url: &str) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(KEEP_OPEN)
            .build()?;
        Ok(Self {
            http,
            url: url.trim_end_matches('/').into(),
            slots: Arc::new(Semaphore::new(PARALLEL)),
        })
    }

    /// Versucht es bei Verbindungsproblemen noch einmal, mit wachsenden Pausen
    async fn get<T>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        read: impl Fn(&[Sample]) -> serde_json::Result<T>,
    ) -> Result<T, PrometheusError> {
        let mut pause = FIRST_PAUSE;
        for _ in 1..ATTEMPTS {
            match self.try_get(path, params, &read).await {
                Err(PrometheusError::Unreachable) => tokio::time::sleep(pause).await,
                result => return result,
            }
            pause *= 2;
        }
        self.try_get(path, params, &read).await
    }

    /// Ein einzelner Versuch. Belegt nur so lange einen Platz, nicht in den Pausen dazwischen.
    /// `read` macht aus der Antwort das Ergebnis, danach ist ihr Speicher sofort wieder frei
    async fn try_get<T>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        read: impl Fn(&[Sample]) -> serde_json::Result<T>,
    ) -> Result<T, PrometheusError> {
        // Schlaegt nur fehl, wenn die Semaphore geschlossen wird, und das passiert nie
        let _slot = self.slots.acquire().await;
        let request = self
            .http
            .get(format!("{}/api/v1/{path}", self.url))
            .query(params);
        let unreachable = |e: reqwest::Error| {
            eprintln!("Prometheus: {e:?}");
            // Nach der vollen Wartezeit nicht noch einmal genauso lange warten
            if e.is_timeout() {
                PrometheusError::Timeout
            } else {
                PrometheusError::Unreachable
            }
        };
        let unexpected = |e: serde_json::Error| {
            eprintln!("Prometheus: {e:?}");
            PrometheusError::Unexpected
        };
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable)?;
        let response: Response = serde_json::from_slice(&body).map_err(|e| {
            // Beim Starten kommt 503 mit einfachem Text. Fehler einer Abfrage kommen auch bei 503
            // als JSON, deshalb entscheidet der Status erst, wenn sich der Inhalt nicht lesen laesst
            if status.is_server_error() {
                eprintln!("Prometheus: {status}");
                PrometheusError::Unreachable
            } else {
                unexpected(e)
            }
        })?;
        match (response.data, response.error) {
            (Some(data), None) => read(&data.result).map_err(unexpected),
            (_, error) => Err(error.map_or(PrometheusError::Empty, PrometheusError::Query)),
        }
    }

    /// Werte zu einem Zeitpunkt
    async fn instant(
        &self,
        query: &str,
        legend: &str,
        now: i64,
    ) -> Result<Box<[Reading]>, PrometheusError> {
        let params = [("query", query), ("time", &now.to_string())];
        let reading = |sample: &Sample| {
            Some(Reading {
                value: sample.value.as_ref()?.value.0?,
                name: sample.metric.fill(legend),
            })
        };
        self.get("query", &params, |samples| {
            Ok(samples.iter().filter_map(reading).collect())
        })
        .await
    }

    /// Verlauf ueber die ganze Zeitachse
    async fn range(
        &self,
        query: &str,
        legend: &str,
        grid: Grid,
    ) -> Result<Box<[Series]>, PrometheusError> {
        let params = [
            ("query", query),
            ("start", &grid.start.to_string()),
            ("end", &grid.end().to_string()),
            ("step", &grid.step.to_string()),
        ];
        let series = |sample: &Sample| {
            Ok(Series {
                name: sample.metric.fill(legend),
                points: points(sample.values, grid)?,
                ..Series::default()
            })
        };
        self.get("query_range", &params, |samples| {
            samples.iter().map(series).collect()
        })
        .await
    }

    pub async fn board(&self, def: &boards::Board, containers: &[Container], range: u32) -> Board {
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
                error: Some(error.to_string()),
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
    async fn data(&self, def: &boards::Panel, scope: Scope<'_>) -> Result<Data, PrometheusError> {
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
    ) -> Result<Answer, PrometheusError> {
        let query = &def.queries[index];
        let text = query.query.replace("$rate", &rate_window(grid));
        let instant = async {
            match def.kind {
                Kind::Chart => Ok(Box::default()),
                _ => self.instant(&text, &query.legend, now).await,
            }
        };
        let range = async {
            match def.kind {
                Kind::Chart | Kind::Stat => self.range(&text, &query.legend, grid).await,
                _ => Ok(Box::default()),
            }
        };
        let (now, mut series) = try_join(instant, range).await?;
        series.sort_by(|a, b| a.name.cmp(&b.name));
        for s in &mut series {
            s.query = index;
        }
        fix_colors(&mut series, def, query);
        Ok(Answer { now, series })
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

/// Uebernimmt die Farben aus dashboards.toml
fn fix_colors(series: &mut [Series], def: &boards::Panel, query: &boards::Query) {
    // Mehrere Kurven in derselben Farbe waeren nicht zu unterscheiden
    let color = query.color.filter(|_| series.len() == 1);
    for s in series {
        if let Some(color) = def.colors.get(s.name.as_str()).copied().or(color) {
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
fn points(values: Option<&RawValue>, grid: Grid) -> serde_json::Result<Box<[Option<f64>]>> {
    let mut points = vec![None; grid.len].into_boxed_slice();
    let values: Box<[Measurement]> = match values {
        Some(json) => serde_json::from_str(json.get())?,
        None => Box::default(),
    };
    for Measurement { time, value } in values {
        let index = (time as i64 - grid.start) / grid.step;
        if let Some(point) = usize::try_from(index).ok().and_then(|i| points.get_mut(i)) {
            *point = value.0;
        }
    }
    Ok(points)
}

/// Feste Farbe je Dienst, alle anderen Container werden zu einer grauen Kurve addiert
fn fold_containers(series: Vec<Series>, containers: &[Container], len: usize) -> Vec<Series> {
    let mut known = vec![];
    let mut rest: Option<Series> = None;
    for mut s in series {
        let mut places = containers.iter().zip(Color::auto());
        if let Some((_, color)) = places.find(|(c, _)| c.name() == s.name) {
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

    /// Fragt ein falsches Prometheus, das der Reihe nach diese Antworten schickt und jeweils
    /// auflegt. Eine leere Antwort heisst: gar nicht antworten. Dazu die Zahl der Anfragen
    async fn ask(answers: &[&str]) -> (Result<usize, PrometheusError>, usize) {
        use std::{
            io::{Read, Write},
            sync::atomic::{AtomicUsize, Ordering},
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let answers: Vec<_> = answers.iter().map(|&a| a.to_owned()).collect();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                seen.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0; 4096]);
                if answer.is_empty() {
                    std::thread::sleep(Duration::from_secs(2));
                }
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        let http = reqwest::Client::builder().timeout(Duration::from_millis(500));
        let prometheus = Prometheus {
            http: http.build().unwrap(),
            ..Prometheus::new(&url).unwrap()
        };
        let result = prometheus.get("query", &[], |s| Ok(s.len())).await;
        (result, count.load(Ordering::SeqCst))
    }

    fn answer(status: &str, body: &str) -> String {
        let len = body.len();
        format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {len}\r\n\r\n{body}")
    }

    #[tokio::test]
    async fn fehler_und_neue_versuche() {
        use PrometheusError::{Empty, Query, Timeout, Unexpected, Unreachable};
        let ok = &*answer("200 OK", r#"{"data": {"result": []}}"#);
        let starting = &*answer("503 Service Unavailable", "Service Unavailable");
        // Reisst mitten in der Antwort ab
        let torn = &ok[..ok.len() - 5];
        assert!(matches!(ask(&[ok]).await, (Ok(0), 1)));
        assert!(matches!(ask(&[starting, torn, ok]).await, (Ok(0), 3)));
        let down = ask(&[starting, starting, starting, ok]).await;
        assert!(matches!(down, (Err(Unreachable), 3)));

        // Hier hilft kein neuer Versuch
        let slow = answer("503 Service Unavailable", r#"{"error": "zu langsam"}"#);
        let slow = ask(&[&slow, ok]).await;
        assert!(matches!(slow, (Err(Query(message)), 1) if message == "zu langsam"));
        let broken = ask(&[&answer("200 OK", "hmm?"), ok]).await;
        assert!(matches!(broken, (Err(Unexpected), 1)));
        let empty = ask(&[&answer("200 OK", "{}"), ok]).await;
        assert!(matches!(empty, (Err(Empty), 1)));
        assert!(matches!(ask(&["", ok]).await, (Err(Timeout), 1)));
    }

    #[test]
    fn punkte_einordnen() {
        let grid = Grid {
            start: 60,
            step: 60,
            len: 3,
        };
        let read = |json: &str| points(Some(serde_json::from_str(json).unwrap()), grid);
        let out = read(r#"[[60, "1"], [180, "3"], [240, "4"]]"#).unwrap();
        assert_eq!(*out, [Some(1.0), None, Some(3.0)]);
        assert!(read(r#"{"a": 1}"#).is_err());
        assert_eq!(*points(None, grid).unwrap(), [None; 3]);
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
        let labels: Labels = serde_json::from_str(r#"{"port": "22", "protokoll": "TCP"}"#).unwrap();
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
        let labels: Labels =
            serde_json::from_str(r#"{"a": "{{b}}", "b": "x", "c": "\"\u00e4\""}"#).unwrap();
        assert_eq!(labels.fill("{{a}}"), "{{b}}");
        // Nur maskierter Text wird kopiert
        assert_eq!(labels.fill("{{c}}"), "\"ä\"");
        let borrowed = |key: &str| matches!(labels.0[key].0, Cow::Borrowed(_));
        assert!(borrowed("a") && !borrowed("c"));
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
            &["jellyfin", "pihole"].map(|name| Container::try_from(Box::from(name)).unwrap()),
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
