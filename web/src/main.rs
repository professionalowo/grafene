mod axis;
mod chart;
mod colors;
mod dashboards;
mod header;
mod icons;
mod login;
mod panel;
mod plot;
mod settings;
mod theme;
mod title;

use dashboards::{Dashboards, FirstBoard};
use gloo_net::http::{Request, Response};
use grafene_shared::BoardInfo;
use leptos::{prelude::*, task::spawn_local};
use login::LoginForm;
use std::borrow::Cow;
use theme::watch_theme;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[derive(Clone, PartialEq)]
pub enum View {
    Loading,
    Login,
    Boards(Vec<BoardInfo>),
    Failed(Cow<'static, str>),
}

enum Failure {
    LoggedOut,
    Other(Cow<'static, str>),
}

/// For ARIA attributes, which need the word instead of just being present
const fn flag(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

async fn get<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, Failure> {
    let offline = |_| Failure::Other("Server nicht erreichbar".into());
    let response: Response = Request::get(url).send().await.map_err(offline)?;
    match response.status() {
        200 => {
            // `json()` would first turn the text into a UTF-16 string
            let body = response.binary().await.map_err(offline)?;
            serde_json::from_slice(&body)
                .map_err(|e| Failure::Other(format!("Unerwartete Antwort: {e}").into()))
        }
        401 => Err(Failure::LoggedOut),
        code => Err(Failure::Other(
            format!("Server antwortet mit Fehler {code}").into(),
        )),
    }
}

#[component]
fn App() -> impl IntoView {
    provide_context(watch_theme());
    provide_context(plot::start_renderer());
    let view = RwSignal::new(View::Loading);
    let first = FirstBoard::default();
    let load = move || {
        first.request();
        spawn_local(async move {
            view.set(match get("/api/boards").await {
                Ok(boards) => View::Boards(boards),
                Err(Failure::LoggedOut) => View::Login,
                Err(Failure::Other(e)) => View::Failed(e),
            });
        });
    };
    load();
    move || match view.get() {
        View::Loading => ().into_any(),
        View::Login => view! { <LoginForm done=load /> }.into_any(),
        View::Boards(boards) => view! { <Dashboards boards first view /> }.into_any(),
        View::Failed(error) => view! {
            <div class="notice" role="alert">
                {error} " " <button on:click=move |_| load()>"Erneut versuchen"</button>
            </div>
        }
        .into_any(),
    }
}
