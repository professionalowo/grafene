use serde::Deserialize;
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Read { path: String, source: io::Error },
    /// Without the original error, because it quotes the line, which may contain the password
    #[error("{path}: {message}")]
    Invalid { path: String, message: String },
    #[error("{path}: password must not be empty")]
    EmptyPassword { path: String },
}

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
    pub fn load() -> Result<Self, ConfigError> {
        let path = std::env::var("GRAFENE_CONFIG").unwrap_or_else(|_| "grafene.toml".into());
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        match toml::from_str::<Self>(&text) {
            Ok(config) if config.password.trim().is_empty() => {
                Err(ConfigError::EmptyPassword { path })
            }
            Ok(config) => Ok(config),
            Err(e) => Err(ConfigError::Invalid {
                path,
                message: e.message().to_owned(),
            }),
        }
    }
}
