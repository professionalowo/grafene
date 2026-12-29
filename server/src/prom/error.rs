//! Was bei einer Abfrage schiefgehen kann.
use thiserror::Error;

#[derive(Debug, Error)]
pub(super) enum PrometheusError {
    /// Verbindungsproblem, ein neuer Versuch kann helfen
    #[error("Prometheus nicht erreichbar")]
    Unreachable,
    #[error("Prometheus antwortet nicht rechtzeitig")]
    Timeout,
    #[error("Unerwartete Antwort von Prometheus")]
    Unexpected,
    #[error("Leere Antwort von Prometheus")]
    Empty,
    #[error("{0}")]
    Query(String),
}
