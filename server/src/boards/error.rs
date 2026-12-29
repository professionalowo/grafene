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
