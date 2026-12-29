//! Einstellungen aus grafene.toml.
use serde::Deserialize;
use std::{
    error::Error,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub password: String,
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    #[serde(default = "default_prometheus")]
    pub prometheus: String,
    /// Eigene Dashboards, sonst gelten die eingebauten
    pub dashboards: Option<PathBuf>,
    /// Ordner mit dem gebauten Frontend
    #[serde(default = "default_web_dir")]
    pub web_dir: PathBuf,
}
fn default_listen() -> SocketAddr {
    (Ipv4Addr::UNSPECIFIED, 3000).into()
}
fn default_prometheus() -> String {
    "http://prometheus:9090".into()
}
fn default_web_dir() -> PathBuf {
    "www".into()
}

impl Config {
    pub fn load() -> Result<Self, Box<dyn Error>> {
        let path = std::env::var("GRAFENE_CONFIG").unwrap_or_else(|_| "grafene.toml".into());
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
        // Nur message(): die volle Meldung zitiert die Zeile, also evtl. das Passwort
        let config: Self = toml::from_str(&text).map_err(|e| format!("{path}: {}", e.message()))?;
        if config.password.trim().is_empty() {
            return Err(format!("{path}: password darf nicht leer sein").into());
        }
        Ok(config)
    }
}
