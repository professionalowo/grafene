//! Die Verbindung zu Prometheus: Abfragen schicken, bei Bedarf wiederholen, Antworten lesen.
use super::{
    error::PrometheusError,
    points::points,
    response::{Response, Sample},
};
use grafene_shared::{Grid, Reading, Series};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

/// So viele Abfragen laufen gleichzeitig. Jede braucht Platz fuer ihre Antwort, und jede offene
/// Verbindung behaelt ihren Lesepuffer. Mehr als 6 machten es auf dem Server nicht mehr schneller
const PARALLEL: usize = 6;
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
    pub(super) async fn instant(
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
    pub(super) async fn range(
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
