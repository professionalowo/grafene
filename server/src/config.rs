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
    /// The built-in dashboards apply if this is missing
    pub dashboards: Option<PathBuf>,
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
        // The full error quotes the line, which may contain the password
        let config: Self = toml::from_str(&text).map_err(|e| format!("{path}: {}", e.message()))?;
        if config.password.trim().is_empty() {
            return Err(format!("{path}: password must not be empty").into());
        }
        Ok(config)
    }
}
