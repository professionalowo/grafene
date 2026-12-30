use std::io;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditError {
    #[error("Die eingebauten Dashboards lassen sich nicht ändern")]
    ReadOnly,
    /// The entry no longer matches what the browser showed
    #[error("Der Eintrag wurde inzwischen geändert, bitte die Seite neu laden")]
    Changed,
    #[error("{0}")]
    Invalid(String),
    /// The file was already invalid before the edit
    #[error("dashboards.toml ist fehlerhaft: {0}")]
    Broken(String),
    #[error("dashboards.toml lässt sich nicht speichern: {0}")]
    Storage(#[source] io::Error),
}

#[derive(Debug, Error)]
pub(super) enum PanelError {
    #[error("query fehlt")]
    MissingQuery,
    #[error("entweder query oder queries angeben, nicht beides")]
    AmbiguousQuery,
    #[error("legend und color gehoeren bei queries in die einzelnen Eintraege")]
    MisplacedQueryField,
    #[error("color und colors gehen nur bei chart und stat, und nicht mit by_container")]
    Colors,
    #[error("warn und critical muessen normale Zahlen sein")]
    NonFiniteLimit,
    #[error("warn/critical und warn_below/critical_below nicht mischen")]
    MixedLimits,
    #[error("critical muss strenger sein als warn")]
    LimitOrder,
    #[error("w muss 1-24 sein und h 1-40")]
    Size,
    #[error("min muss kleiner sein als max")]
    Range,
}
