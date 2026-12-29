//! Was bei einer Abfrage schiefgehen kann.
use std::fmt;

#[derive(Debug)]
pub(super) enum PrometheusError {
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
