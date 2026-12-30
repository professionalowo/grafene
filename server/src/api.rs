use crate::{
    auth,
    boards::{self, EditError},
    prom,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use grafene_shared::{Board, BoardInfo, DEFAULT_RANGE, RANGES, Recolor, Rename};
use serde::Deserialize;
use std::sync::Arc;
use tower_http::{
    CompressionLevel, compression::CompressionLayer, services::ServeDir,
    set_header::SetResponseHeaderLayer,
};

/// The hash allows the inline script in `index.html`
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' 'sha256-e2lQhFMMb6KoBMfkNDH6kVgeuY4+M384y1SCuROV8ko='; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

pub struct App {
    pub auth: auth::Auth,
    pub boards: boards::Store,
    pub prometheus: prom::Prometheus,
}

/// New routes require a login, exceptions are listed in `auth::PUBLIC`
fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/boards", get(list))
        .route("/api/board", get(board))
        .route("/api/board/{uid}", get(board))
        .route("/api/board/{uid}/title", put(rename))
        .route("/api/board/{uid}/color", put(recolor))
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/healthz", get(|| async { "ok" }))
}

pub fn router(app: Arc<App>, web_dir: &std::path::Path) -> Router {
    let header = |name: HeaderName, value| {
        SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value))
    };
    let api = routes()
        .layer(middleware::from_fn_with_state(app.clone(), auth::require))
        .layer(CompressionLayer::new().quality(CompressionLevel::Fastest))
        .layer(header(header::CACHE_CONTROL, "no-store"));
    // Public, because the login form is part of it
    let files = Router::new()
        .fallback_service(
            ServeDir::new(web_dir)
                .precompressed_br()
                .precompressed_gzip(),
        )
        // Browsers still cache, but revalidate on every use
        .layer(header(header::CACHE_CONTROL, "no-cache"));
    api.merge(files)
        .layer(header(
            header::CONTENT_SECURITY_POLICY,
            CONTENT_SECURITY_POLICY,
        ))
        .layer(header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(header::REFERRER_POLICY, "no-referrer"))
        .with_state(app)
}

async fn list(State(app): State<Arc<App>>) -> Json<Box<[BoardInfo]>> {
    let info = |b: &boards::Board| BoardInfo {
        uid: b.uid.clone(),
        title: b.title.clone(),
        rows: b.layout(),
    };
    Json(app.boards.get().boards.list.iter().map(info).collect())
}

#[derive(Deserialize)]
struct BoardQuery {
    range: Option<u32>,
}

/// Without a name this is the first board
async fn board(
    State(app): State<Arc<App>>,
    uid: Option<Path<String>>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Board>, StatusCode> {
    let range = query.range.unwrap_or(DEFAULT_RANGE);
    if !RANGES.iter().any(|(seconds, _)| *seconds == range) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let current = app.boards.get();
    let boards = &current.boards;
    let def = match &uid {
        Some(uid) => boards.find(uid),
        None => boards.list.first(),
    };
    let def = def.ok_or(StatusCode::NOT_FOUND)?;
    let board = app.prometheus.board(def, &boards.containers, range).await;
    Ok(Json(Board {
        config_error: current.error,
        editable: app.boards.editable(),
        ..board
    }))
}

impl IntoResponse for EditError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::ReadOnly => StatusCode::FORBIDDEN,
            Self::Changed | Self::Broken(_) => StatusCode::CONFLICT,
            Self::InvalidTitle
            | Self::NotColorable
            | Self::UnlistedContainer
            | Self::ColorUnavailable
            | Self::InvalidResult(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, self.to_string()).into_response()
    }
}

/// Runs on the blocking pool, so the single async thread keeps serving requests
async fn save(
    change: impl FnOnce() -> Result<(), EditError> + Send + 'static,
) -> Result<StatusCode, EditError> {
    tokio::task::spawn_blocking(change)
        .await
        .map_err(|e| EditError::Storage(e.into()))??;
    Ok(StatusCode::NO_CONTENT)
}

async fn rename(
    State(app): State<Arc<App>>,
    Path(uid): Path<String>,
    Json(change): Json<Rename>,
) -> Result<StatusCode, EditError> {
    save(move || app.boards.rename(&uid, &change)).await
}

async fn recolor(
    State(app): State<Arc<App>>,
    Path(uid): Path<String>,
    Json(change): Json<Recolor>,
) -> Result<StatusCode, EditError> {
    save(move || app.boards.recolor(&uid, &change)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, prelude::BASE64_STANDARD};
    use sha2::{Digest, Sha256};

    #[test]
    fn policy_allows_inline_script() {
        let html = include_str!("../../web/static/index.html");
        let (_, rest) = html.split_once("<script>").unwrap();
        let (script, rest) = rest.split_once("</script>").unwrap();
        assert!(!rest.contains("<script>"));
        let hash = BASE64_STANDARD.encode(Sha256::digest(script));
        let allowed = format!("script-src 'self' 'wasm-unsafe-eval' 'sha256-{hash}';");
        assert!(CONTENT_SECURITY_POLICY.contains(&allowed), "{allowed}");
    }
}
