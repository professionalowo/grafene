use std::sync::Arc;
use thiserror::Error;

#[derive(Clone, Debug, Error)]
pub enum RequestError {
    #[error("Bitte neu anmelden")]
    LoggedOut,
    #[error("Server nicht erreichbar")]
    Unreachable,
    #[error("Server antwortet mit Fehler {0}")]
    Status(u16),
    #[error("Unerwartete Antwort: {0}")]
    Unexpected(#[source] Arc<serde_json::Error>),
    /// With the explanation of the server
    #[error("{0}")]
    Rejected(String),
    #[error("Nicht gespeichert")]
    NotSaved,
    #[error("Abmelden fehlgeschlagen")]
    LogoutFailed,
}

#[derive(Clone, Copy, Debug, Error)]
pub enum LoginError {
    #[error("Falsches Passwort")]
    WrongPassword,
    #[error("Zu viele Versuche, bitte kurz warten")]
    TooManyAttempts,
    #[error("Server nicht erreichbar")]
    Unreachable,
}
