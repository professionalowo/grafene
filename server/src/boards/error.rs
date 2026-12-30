use std::{io, sync::Arc};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditError {
    #[error("Die eingebauten Dashboards lassen sich nicht ändern")]
    ReadOnly,
    /// The entry no longer matches what the browser showed
    #[error("Der Eintrag wurde inzwischen geändert, bitte die Seite neu laden")]
    Changed,
    #[error("Der Name muss 1 bis 100 Zeichen lang sein")]
    InvalidTitle,
    #[error("Farben gibt es nur bei Verläufen")]
    NotColorable,
    #[error("Nur Container aus der Liste containers haben eine eigene Farbe")]
    UnlistedContainer,
    #[error("Diese Farbe ist erst frei, wenn mehr Container in der Liste stehen")]
    ColorUnavailable,
    #[error("Die Änderung wäre ungültig: {0}")]
    InvalidResult(#[source] ParseError),
    /// The file was already invalid before the edit
    #[error("dashboards.toml ist fehlerhaft: {0}")]
    Broken(String),
    #[error("dashboards.toml lässt sich nicht speichern: {0}")]
    Storage(#[source] io::Error),
}

#[derive(Debug, Error)]
pub enum ParseError {
    #[error(transparent)]
    Toml(#[from] toml::de::Error),
    #[error("kein Dashboard angelegt")]
    NoDashboards,
    #[error("containers: hoechstens 8, mehr Farben sind nicht unterscheidbar")]
    TooManyContainers,
    #[error("uid \"{0}\": nur a-z, 0-9, - und _ erlaubt")]
    InvalidUid(Arc<str>),
    #[error("uid \"{0}\" ist doppelt")]
    DuplicateUid(Arc<str>),
    #[error("Dashboard \"{uid}\", Panel \"{title}\": {source}")]
    Panel {
        uid: Arc<str>,
        title: Arc<str>,
        source: PanelError,
    },
}

#[derive(Debug, Error)]
pub enum PanelError {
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
