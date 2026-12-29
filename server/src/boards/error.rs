//! Was beim Aendern der Dashboards schiefgehen kann.
use std::io;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditError {
    /// Die eingebauten Dashboards haben keine Datei
    #[error("Die eingebauten Dashboards lassen sich nicht ändern")]
    ReadOnly,
    /// Jemand anders war schneller, die Stelle sieht nicht mehr so aus wie im Browser
    #[error("Der Eintrag wurde inzwischen geändert, bitte die Seite neu laden")]
    Changed,
    /// Der neue Wert geht nicht
    #[error("{0}")]
    Invalid(String),
    /// Die Datei war schon vorher fehlerhaft
    #[error("dashboards.toml ist fehlerhaft: {0}")]
    Broken(String),
    #[error("dashboards.toml lässt sich nicht speichern: {0}")]
    Storage(#[source] io::Error),
}
