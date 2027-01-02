mod api;
mod auth;
mod boards;
mod config;
mod prom;

use config::{Config, ConfigError};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};
use thiserror::Error;

#[derive(Debug, Error)]
enum StartError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Boards(#[from] boards::OpenError),
    #[error("prometheus: {0}")]
    Prometheus(#[from] reqwest::Error),
    #[error("{address}: {source}")]
    Listen {
        address: SocketAddr,
        source: io::Error,
    },
    #[error("server: {0}")]
    Serve(#[source] io::Error),
    #[error("healthcheck: {0}")]
    Healthcheck(#[from] HealthcheckError),
}

#[derive(Debug, Error)]
enum HealthcheckError {
    #[error(transparent)]
    Connection(#[from] io::Error),
    #[error("not ready")]
    NotReady,
}

// grafene mostly waits for Prometheus, more threads would only cost memory
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), StartError> {
    let config = Config::load()?;
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return Ok(healthcheck(config.listen.port())?);
    }

    let app = Arc::new(api::App {
        auth: auth::Auth::new(config.password),
        boards: boards::Store::open(config.dashboards)?,
        prometheus: prom::Prometheus::new(&config.prometheus)?,
    });
    let address = config.listen;
    let failed = |source| StartError::Listen { address, source };
    let listener = tokio::net::TcpListener::bind(address).await;
    let listener = listener.map_err(failed)?;
    println!(
        "grafene is listening on {}",
        listener.local_addr().map_err(failed)?
    );
    tokio::select! {
        result = async { axum::serve(listener, api::router(app, &config.web_dir)).await } => result.map_err(StartError::Serve)?,
        () = stop() => println!("Stopped"),
    }
    Ok(())
}

/// PID 1 in a container has no default handler for SIGTERM
async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn healthcheck(port: u16) -> Result<(), HealthcheckError> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if &status == b"HTTP/1.1 200" {
        Ok(())
    } else {
        Err(HealthcheckError::NotReady)
    }
}
