use crate::{
    error::LoginError,
    icons::{LOCK, LOGO, icon},
};
use gloo_net::http::Request;
use grafene_shared::Login;
use leptos::{ev, prelude::*, task::spawn_local};

#[component]
pub fn LoginForm(done: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<LoginError>);
    let busy = RwSignal::new(false);
    let submit = move |event: ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let body = Login {
                password: password.get_untracked(),
            };
            let status = match Request::post("/api/login").json(&body) {
                Ok(request) => request.send().await.map(|r| r.status()).unwrap_or(0),
                Err(_) => 0,
            };
            busy.set(false);
            match status {
                204 => done(),
                401 => error.set(Some(LoginError::WrongPassword)),
                429 => error.set(Some(LoginError::TooManyAttempts)),
                _ => error.set(Some(LoginError::Unreachable)),
            }
        });
    };
    view! {
        <form class="login" on:submit=submit>
            <h1>{icon(LOGO)}"grafene"</h1>
            <label>
                "Passwort"
                <span class="field">
                    {icon(LOCK)}
                    <input type="password" autocomplete="current-password" autofocus required
                        on:input=move |e| password.set(event_target_value(&e)) />
                </span>
            </label>
            {move || error.get().map(|e| view! { <div role="alert">{e.to_string()}</div> })}
            <button class="primary" disabled=move || busy.get()>"Anmelden" <span aria-hidden="true">"->"</span></button>
        </form>
    }
}
