mod axis;
mod chart;
mod colors;
mod dashboards;
mod error;
mod header;
mod icons;
mod login;
mod page;
mod panel;
mod plot;
mod settings;
mod theme;
mod title;

use dashboards::{Dashboards, FirstBoard};
use error::RequestError;
use gloo_net::http::{Request, Response};
use grafene_shared::BoardInfo;
use leptos::{prelude::*, task::spawn_local};
use login::LoginForm;
use std::sync::Arc;
use theme::watch_theme;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[derive(Clone)]
pub enum View {
    Loading,
    Login,
    Boards(Vec<BoardInfo>),
    Failed(RequestError),
}

/// For ARIA attributes, which need the word instead of just being present
const fn flag(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

async fn get<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, RequestError> {
    let offline = |_| RequestError::Unreachable;
    let response: Response = Request::get(url).send().await.map_err(offline)?;
    match response.status() {
        200 => {
            // `json()` would first turn the text into a UTF-16 string
            let body = response.binary().await.map_err(offline)?;
            serde_json::from_slice(&body).map_err(|e| RequestError::Unexpected(Arc::new(e)))
        }
        401 => Err(RequestError::LoggedOut),
        code => Err(RequestError::Status(code)),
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
                Err(RequestError::LoggedOut) => View::Login,
                Err(e) => View::Failed(e),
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
                {error.to_string()} " " <button on:click=move |_| load()>"Erneut versuchen"</button>
            </div>
        }
        .into_any(),
    }
}
