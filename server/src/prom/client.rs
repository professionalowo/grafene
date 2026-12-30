use super::{
    answer::{ReadAnswer, ReadReading, ReadSeries},
    error::PrometheusError,
};
use grafene_shared::{Grid, Reading, Series};
use serde::de::DeserializeSeed;
use std::time::Duration;
use tokio::sync::Semaphore;

/// More than 6 was not faster when measured, and every connection costs memory
const PARALLEL: usize = 6;
const ATTEMPTS: u32 = 3;
const FIRST_PAUSE: Duration = Duration::from_millis(200);
const KEEP_OPEN: Duration = Duration::from_secs(2);

pub struct Prometheus {
    http: reqwest::Client,
    url: Box<str>,
    slots: Semaphore,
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
            slots: Semaphore::new(PARALLEL),
        })
    }

    async fn get<T>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        read: impl for<'de> DeserializeSeed<'de, Value = Option<T>> + Copy,
    ) -> Result<Box<[T]>, PrometheusError> {
        let mut pause = FIRST_PAUSE;
        for _ in 1..ATTEMPTS {
            match self.try_get(path, params, read).await {
                Err(PrometheusError::Unreachable) => tokio::time::sleep(pause).await,
                result => return result,
            }
            pause *= 2;
        }
        self.try_get(path, params, read).await
    }

    /// Holds a slot for one attempt only, not during the pauses in between
    async fn try_get<T>(
        &self,
        path: &str,
        params: &[(&str, &str)],
        read: impl for<'de> DeserializeSeed<'de, Value = Option<T>> + Copy,
    ) -> Result<Box<[T]>, PrometheusError> {
        // Only fails if the semaphore is closed, which never happens
        let _slot = self.slots.acquire().await;
        let request = self
            .http
            .get(format!("{}/api/v1/{path}", self.url))
            .query(params);
        let unreachable = |e: reqwest::Error| {
            eprintln!("Prometheus: {e:?}");
            // Another attempt would wait just as long
            if e.is_timeout() {
                PrometheusError::Timeout
            } else {
                PrometheusError::Unreachable
            }
        };
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable)?;
        let mut json = serde_json::Deserializer::from_slice(&body);
        let answer = ReadAnswer(read).deserialize(&mut json);
        let answer = answer.and_then(|answer| json.end().map(|()| answer));
        let answer = answer.map_err(|e| {
            // While starting, Prometheus sends 503 with plain text. Query errors can also be 503,
            // but with JSON, so the status only counts if the body cannot be read
            if status.is_server_error() {
                eprintln!("Prometheus: {status}");
                PrometheusError::Unreachable
            } else {
                eprintln!("Prometheus: {e:?}");
                PrometheusError::Unexpected
            }
        })?;
        match (answer.result, answer.error) {
            (Some(result), None) => Ok(result),
            (_, error) => Err(error.map_or(PrometheusError::Empty, PrometheusError::Query)),
        }
    }

    pub(super) async fn instant(
        &self,
        query: &str,
        legend: &str,
        now: i64,
    ) -> Result<Box<[Reading]>, PrometheusError> {
        let params = [("query", query), ("time", &now.to_string())];
        self.get("query", &params, ReadReading { legend }).await
    }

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
        self.get("query_range", &params, ReadSeries { legend, grid })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Queries a fake Prometheus that sends `answers` in order, an empty one means no reply.
    /// Also returns the number of requests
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
        let result = prometheus
            .get("query", &[], ReadReading { legend: "" })
            .await;
        (
            result.map(|readings| readings.len()),
            count.load(Ordering::SeqCst),
        )
    }

    fn answer(status: &str, body: &str) -> String {
        let len = body.len();
        format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {len}\r\n\r\n{body}")
    }

    #[tokio::test]
    async fn errors_and_retries() {
        use PrometheusError::{Empty, Query, Timeout, Unexpected, Unreachable};
        let ok = &*answer("200 OK", r#"{"data": {"result": []}}"#);
        let starting = &*answer("503 Service Unavailable", "Service Unavailable");
        let torn = &ok[..ok.len() - 5];
        assert!(matches!(ask(&[ok]).await, (Ok(0), 1)));
        assert!(matches!(ask(&[starting, torn, ok]).await, (Ok(0), 3)));
        let down = ask(&[starting, starting, starting, ok]).await;
        assert!(matches!(down, (Err(Unreachable), 3)));

        let slow = answer("503 Service Unavailable", r#"{"error": "too slow"}"#);
        let slow = ask(&[&slow, ok]).await;
        assert!(matches!(slow, (Err(Query(message)), 1) if message == "too slow"));
        let broken = ask(&[&answer("200 OK", "hmm?"), ok]).await;
        assert!(matches!(broken, (Err(Unexpected), 1)));
        let empty = ask(&[&answer("200 OK", "{}"), ok]).await;
        assert!(matches!(empty, (Err(Empty), 1)));
        assert!(matches!(ask(&["", ok]).await, (Err(Timeout), 1)));
    }
}
