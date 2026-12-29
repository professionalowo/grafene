//! Was beim Aendern der Dashboards schiefgehen kann.
use std::{fmt, io};

#[derive(Debug)]
pub enum EditError {
    /// Die eingebauten Dashboards haben keine Datei
    ReadOnly,
    /// Jemand anders war schneller, die Stelle sieht nicht mehr so aus wie im Browser
    Changed,
    /// Der neue Wert geht nicht
    Invalid(String),
    /// Die Datei war schon vorher fehlerhaft
    Broken(String),
    Storage(io::Error),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadOnly => f.write_str("Die eingebauten Dashboards lassen sich nicht ändern"),
            Self::Changed => {
                f.write_str("Der Eintrag wurde inzwischen geändert, bitte die Seite neu laden")
            }
            Self::Invalid(reason) => f.write_str(reason),
            Self::Broken(e) => write!(f, "dashboards.toml ist fehlerhaft: {e}"),
            Self::Storage(e) => write!(f, "dashboards.toml lässt sich nicht speichern: {e}"),
        }
    }
}
