mod api;
mod auth;
mod boards;
mod config;
mod prom;

use config::Config;
use std::{
    error::Error,
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    sync::Arc,
    time::Duration,
};

// Ein Thread reicht: grafene wartet fast nur auf Prometheus. Jeder weitere kostet Speicher
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load()?;
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck(config.listen.port());
    }

    let app = api::App {
        auth: Arc::new(auth::Auth::new(config.password)),
        boards: Arc::new(boards::Store::open(config.dashboards)?),
        prometheus: prom::Prometheus::new(&config.prometheus)?,
    };
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    println!("grafene laeuft auf {}", listener.local_addr()?);
    tokio::select! {
        result = async { axum::serve(listener, api::router(app, &config.web_dir)).await } => result?,
        () = stop() => println!("Beendet"),
    }
    Ok(())
}

/// Als PID 1 im Container muss SIGTERM selbst behandelt werden, sonst wartet docker stop 10 s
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

/// Fuer Docker: Im Image gibt es weder Shell noch curl
fn healthcheck(port: u16) -> Result<(), Box<dyn Error>> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if &status == b"HTTP/1.1 200" {
        Ok(())
    } else {
        Err("nicht bereit".into())
    }
}
