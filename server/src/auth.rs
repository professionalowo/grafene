//! Ein Passwort aus der Config, danach eine zufaellige Sitzung im Cookie.
//! Sitzungen liegen nur im RAM: Nach einem Neustart meldet man sich neu an.
use crate::api::App;
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use grafene_shared::Login;
use std::{
    collections::HashMap,
    fmt::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

const COOKIE: &str = "grafene_session";
/// Nur diese Adressen gehen ohne Anmeldung. Alles andere in `api::routes` ist gesperrt
const PUBLIC: [&str; 3] = ["/healthz", "/api/login", "/api/logout"];
const LIFETIME: Duration = Duration::from_secs(7 * 24 * 3600);

pub struct Auth {
    password: String,
    sessions: Mutex<HashMap<String, Instant>>,
    /// Falsche Passwoerter werden nacheinander gebremst, auch bei parallelen Versuchen
    throttle: tokio::sync::Mutex<()>,
}

impl Auth {
    pub fn new(password: String) -> Self {
        Self {
            password,
            sessions: Mutex::default(),
            throttle: Default::default(),
        }
    }

    fn check(&self, password: &str) -> bool {
        self.password.as_bytes().ct_eq(password.as_bytes()).into()
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Instant>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn create(&self) -> Result<String, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        let mut token = String::with_capacity(2 * bytes.len());
        for b in bytes {
            let _ = write!(token, "{b:02x}");
        }
        let now = Instant::now();
        let mut sessions = self.sessions();
        sessions.retain(|_, expires| *expires > now);
        sessions.insert(token.clone(), now + LIFETIME);
        Ok(token)
    }

    fn valid(&self, token: &str) -> bool {
        self.sessions()
            .get(token)
            .is_some_and(|expires| *expires > Instant::now())
    }
}

fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

fn cookie(headers: &HeaderMap, token: &str, max_age: u64) -> String {
    let https = headers
        .get("x-forwarded-proto")
        .is_some_and(|v| v == "https");
    let secure = if https { "; Secure" } else { "" };
    format!("{COOKIE}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Strict{secure}")
}

pub async fn login(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Response {
    {
        let _slot = app.auth.throttle.lock().await;
        if !app.auth.check(&login.password) {
            eprintln!("Anmeldung mit falschem Passwort");
            tokio::time::sleep(Duration::from_millis(500)).await;
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    match app.auth.create() {
        Ok(token) => {
            let cookie = cookie(&headers, &token, LIFETIME.as_secs());
            (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
        }
        Err(e) => {
            eprintln!("Kein Zufall verfuegbar: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Some(token) = token(&headers) {
        app.auth.sessions().remove(token);
    }
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie(&headers, "", 0))],
    )
        .into_response()
}

pub async fn require(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let public = PUBLIC.contains(&request.uri().path());
    if public || token(request.headers()).is_some_and(|t| app.auth.valid(t)) {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwort_und_sitzung() {
        let auth = Auth::new("geheim".into());
        assert!(auth.check("geheim"));
        assert!(!auth.check("geheim2") && !auth.check("") && !auth.check("Geheim"));
        let token = auth.create().unwrap();
        assert_eq!(token.len(), 64);
        assert!(auth.valid(&token) && !auth.valid("") && !auth.valid("abc"));
        auth.sessions().insert("alt".into(), Instant::now());
        assert!(!auth.valid("alt"));
    }

    #[test]
    fn cookie_lesen() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "a=1; grafene_session=xyz; grafene_session2=n"
                .parse()
                .unwrap(),
        );
        assert_eq!(token(&h), Some("xyz"));
        assert!(!cookie(&h, "t", 1).contains("Secure"));
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(cookie(&h, "t", 1).contains("; Secure"));
    }
}
