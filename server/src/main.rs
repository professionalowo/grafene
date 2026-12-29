mod auth;
mod boards;
mod prom;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use boards::EditError;
use grafene_shared::{Board, BoardInfo, DEFAULT_RANGE, RANGES, Recolor, Rename};
use serde::Deserialize;
use std::{
    error::Error,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tower_http::{
    CompressionLevel, compression::CompressionLayer, services::ServeDir,
    set_header::SetResponseHeaderLayer,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    password: String,
    #[serde(default = "default_listen")]
    listen: SocketAddr,
    #[serde(default = "default_prometheus")]
    prometheus: String,
    /// Eigene Dashboards, sonst gelten die eingebauten
    dashboards: Option<PathBuf>,
    /// Ordner mit dem gebauten Frontend
    #[serde(default = "default_web_dir")]
    web_dir: PathBuf,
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

#[derive(Clone)]
struct App {
    auth: Arc<auth::Auth>,
    boards: Arc<boards::Store>,
    prometheus: prom::Prometheus,
}

fn config() -> Result<Config, Box<dyn Error>> {
    let path = std::env::var("GRAFENE_CONFIG").unwrap_or_else(|_| "grafene.toml".into());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    // Nur message(): die volle Meldung zitiert die Zeile, also evtl. das Passwort
    let config: Config = toml::from_str(&text).map_err(|e| format!("{path}: {}", e.message()))?;
    if config.password.trim().is_empty() {
        return Err(format!("{path}: password darf nicht leer sein").into());
    }
    Ok(config)
}

// Ein Thread reicht: grafene wartet fast nur auf Prometheus. Jeder weitere kostet Speicher
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = config()?;
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck(config.listen.port());
    }

    let app = App {
        auth: Arc::new(auth::Auth::new(config.password)),
        boards: Arc::new(boards::Store::open(config.dashboards)?),
        prometheus: prom::Prometheus::new(&config.prometheus)?,
    };
    let header = |name: HeaderName, value| {
        SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value))
    };
    let api = Router::new()
        .route("/api/boards", get(list))
        .route("/api/board/{uid}", get(board))
        .route("/api/board/{uid}/title", put(rename))
        .route("/api/board/{uid}/color", put(recolor))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::require))
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/healthz", get(|| async { "ok" }))
        // Stufe 1 braucht rund ein Siebtel der Rechenzeit und wird nur wenig groesser
        .layer(CompressionLayer::new().quality(CompressionLevel::Fastest))
        .layer(header(header::CACHE_CONTROL, "no-store"));
    let files = Router::new()
        .fallback_service(ServeDir::new(config.web_dir).precompressed_gzip())
        // Browser fragen immer nach, ob sich etwas geaendert hat (304)
        .layer(header(header::CACHE_CONTROL, "no-cache"));
    let router = api
        .merge(files)
        .layer(header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ))
        .layer(header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(header::REFERRER_POLICY, "no-referrer"))
        .with_state(app);

    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    println!("grafene laeuft auf {}", listener.local_addr()?);
    tokio::select! {
        result = async { axum::serve(listener, router).await } => result?,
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

async fn list(State(app): State<App>) -> Json<Box<[BoardInfo]>> {
    let info = |b: &boards::Board| BoardInfo {
        uid: b.uid.clone(),
        title: b.title.clone(),
    };
    Json(app.boards.get().boards.list.iter().map(info).collect())
}

#[derive(Deserialize)]
struct BoardQuery {
    range: Option<u32>,
}

async fn board(
    State(app): State<App>,
    Path(uid): Path<String>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Board>, StatusCode> {
    let range = query.range.unwrap_or(DEFAULT_RANGE);
    if !RANGES.iter().any(|(seconds, _)| *seconds == range) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let current = app.boards.get();
    let boards = &current.boards;
    let def = boards.find(&uid).ok_or(StatusCode::NOT_FOUND)?;
    let board = app.prometheus.board(def, &boards.containers, range).await;
    Ok(Json(Board {
        config_error: current.error,
        editable: app.boards.editable(),
        ..board
    }))
}

/// Der Browser zeigt den Text als Meldung an
impl IntoResponse for EditError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::ReadOnly => StatusCode::FORBIDDEN,
            Self::Changed | Self::Broken(_) => StatusCode::CONFLICT,
            Self::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, self.to_string()).into_response()
    }
}

async fn rename(
    State(app): State<App>,
    Path(uid): Path<String>,
    Json(change): Json<Rename>,
) -> Result<StatusCode, EditError> {
    app.boards.rename(&uid, &change)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn recolor(
    State(app): State<App>,
    Path(uid): Path<String>,
    Json(change): Json<Recolor>,
) -> Result<StatusCode, EditError> {
    app.boards.recolor(&uid, &change)?;
    Ok(StatusCode::NO_CONTENT)
}
