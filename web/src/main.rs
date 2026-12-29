mod chart;
mod colors;
mod panel;
mod title;

use gloo_net::http::{Request, Response};
use grafene_shared::{Board, BoardInfo, DEFAULT_RANGE, Login, RANGES, Target};
use leptos::{ev, prelude::*, task::spawn_local};
use std::time::Duration;
use title::{Page, Title};

const REFRESH: Duration = Duration::from_secs(60);

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[derive(Clone, PartialEq)]
pub enum View {
    Loading,
    Login,
    Boards(Vec<BoardInfo>),
    Failed(String),
}

enum Failure {
    LoggedOut,
    Other(String),
}

async fn get<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, Failure> {
    let offline = |_| Failure::Other("Server nicht erreichbar".to_owned());
    let response: Response = Request::get(url).send().await.map_err(offline)?;
    match response.status() {
        200 => response
            .json()
            .await
            .map_err(|e| Failure::Other(format!("Unerwartete Antwort: {e}"))),
        401 => Err(Failure::LoggedOut),
        code => Err(Failure::Other(format!(
            "Server antwortet mit Fehler {code}"
        ))),
    }
}

#[component]
fn App() -> impl IntoView {
    let view = RwSignal::new(View::Loading);
    let load = move || {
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
        View::Boards(boards) => view! { <Dashboards boards view /> }.into_any(),
        View::Failed(error) => view! {
            <div class="notice" role="alert">
                {error} " " <button on:click=move |_| load()>"Erneut versuchen"</button>
            </div>
        }
        .into_any(),
    }
}

#[component]
fn LoginForm(done: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<&str>);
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
                401 => error.set(Some("Falsches Passwort")),
                429 => error.set(Some("Zu viele Versuche, bitte kurz warten")),
                _ => error.set(Some("Server nicht erreichbar")),
            }
        });
    };
    view! {
        <form class="login" on:submit=submit>
            <h1>"grafene"</h1>
            <label>
                "Passwort"
                <input type="password" autocomplete="current-password" autofocus required
                    on:input=move |e| password.set(event_target_value(&e)) />
            </label>
            {move || error.get().map(|e| view! { <div role="alert">{e}</div> })}
            <button class="primary" disabled=move || busy.get()>"Anmelden"</button>
        </form>
    }
}

fn hash() -> String {
    window()
        .location()
        .hash()
        .unwrap_or_default()
        .trim_start_matches('#')
        .to_owned()
}

#[component]
fn Dashboards(boards: Vec<BoardInfo>, view: RwSignal<View>) -> impl IntoView {
    let boards = RwSignal::new(boards);
    let current = move || {
        let wanted = hash();
        boards.with_untracked(|b| {
            b.iter()
                .find(|b| b.uid == wanted)
                .or(b.first())
                .map(|b| b.uid.clone())
        })
    };
    let selected = RwSignal::new(current());
    let range = RwSignal::new(DEFAULT_RANGE);
    let board = RwSignal::new(None::<Board>);
    let stale = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Zaehlt Anfragen, damit eine langsame alte Antwort keine neuere ueberschreibt
    let request = StoredValue::new(0u32);

    let refresh = Callback::new(move |()| {
        let Some(uid) = selected.get_untracked() else {
            return;
        };
        let url = format!("/api/board/{uid}?range={}", range.get_untracked());
        let id = request.get_value() + 1;
        request.set_value(id);
        spawn_local(async move {
            let result = get::<Board>(&url).await;
            // Nach dem Abmelden gibt es die Signale nicht mehr
            if request.try_get_value() != Some(id) {
                return;
            }
            match result {
                Ok(new) => {
                    board.set(Some(new));
                    error.set(None);
                    stale.set(false);
                }
                Err(Failure::LoggedOut) => view.set(View::Login),
                Err(Failure::Other(e)) => error.set(Some(e)),
            }
        });
    });

    Effect::new(move || {
        selected.track();
        range.track();
        stale.set(true);
        refresh.run(());
    });
    Effect::new(move || {
        let uid = selected.get();
        boards.with(|b| {
            if let Some(b) = b.iter().find(|b| Some(&b.uid) == uid.as_ref()) {
                document().set_title(&format!("{} · grafene", b.title));
            }
        });
    });
    let on_hash = window_event_listener(ev::hashchange, move |_| {
        selected.set(current());
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    let timer = set_interval_with_handle(
        move || {
            if !document().hidden() {
                refresh.run(());
            }
        },
        REFRESH,
    );
    // Zurueck im Tab: sofort aktuelle Werte statt bis zu einer Minute alte
    let on_visible = window_event_listener(ev::visibilitychange, move |_| {
        if !document().hidden() {
            refresh.run(());
        }
    });
    on_cleanup(move || {
        on_hash.remove();
        on_visible.remove();
        if let Ok(timer) = timer {
            timer.clear();
        }
    });

    let logout = move |_| {
        spawn_local(async move {
            match Request::post("/api/logout").send().await {
                Ok(r) if r.ok() => view.set(View::Login),
                _ => error.set(Some("Abmelden fehlgeschlagen".to_owned())),
            }
        });
    };
    let config_error = Memo::new(move |_| board.with(|b| b.as_ref()?.config_error.clone()));
    // Panels nur neu aufbauen, wenn sich ihre Anordnung aendert, sonst schliessen sich Tooltips jede Minute
    let layout = Memo::new(move |_| {
        board.with(|b| {
            let b = b.as_ref()?;
            let rows = b.rows.iter().map(|r| {
                r.panels
                    .iter()
                    .map(|p| (p.kind, p.desc.clone(), p.w, p.h))
                    .collect::<Vec<_>>()
            });
            Some((b.uid.clone(), rows.collect::<Vec<_>>()))
        })
    });

    let page = Page {
        board,
        refresh,
        view,
    };

    view! {
        <header>
            <nav>
                {move || boards.get().into_iter().enumerate().map(|(i, b)| {
                    let href = format!("#{}", b.uid);
                    if selected.with(|s| s.as_ref() != Some(&b.uid)) {
                        return view! { <a href=href>{b.title}</a> }.into_any();
                    }
                    let saved = Callback::new(move |new| boards.update(|b| b[i].title = new));
                    let title = b.title.clone();
                    view! {
                        <Title page uid=b.uid target=Target::Dashboard title=b.title saved>
                            <a href=href.clone() aria-current="page">{title.clone()}</a>
                        </Title>
                    }
                    .into_any()
                }).collect_view()}
            </nav>
            <div class="ranges" role="group" aria-label="Zeitraum">
                {RANGES.map(|(seconds, label)| view! {
                    <button aria-pressed=move || (range.get() == seconds).to_string()
                        on:click=move |_| range.set(seconds)>{label}</button>
                }).collect_view()}
            </div>
            <ThemeButton />
            <button on:click=logout>"Abmelden"</button>
        </header>
        {move || error.get().map(|e| view! {
            <div class="notice" role="alert">{e} ". Die Werte unten sind nicht aktuell."</div>
        })}
        {move || config_error.get().map(|e| view! {
            <div class="notice" role="alert">
                "dashboards.toml ist fehlerhaft, es gilt der letzte gültige Stand:" <pre>{e}</pre>
            </div>
        })}
        <main class:stale=move || stale.get()>
            {move || layout.get().map(|(_, rows)| {
                rows.into_iter().enumerate().map(|(r, panels)| view! {
                    <section>
                        <SectionTitle page row=r />
                        <div class="row">
                            {(0..panels.len()).map(|p| view! { <panel::PanelView page row=r index=p /> }).collect_view()}
                        </div>
                    </section>
                }).collect_view()
            })}
        </main>
    }
}

#[component]
fn SectionTitle(page: Page, row: usize) -> impl IntoView {
    let board = page.board;
    let title = Memo::new(move |_| {
        board
            .with(|b| Some(b.as_ref()?.rows.get(row)?.title.clone()))
            .unwrap_or_default()
    });
    let saved = Callback::new(move |new| {
        board.update(|b| {
            if let Some(r) = b.as_mut().and_then(|b| b.rows.get_mut(row)) {
                r.title = new;
            }
        });
    });
    view! {
        <div class="section">
            <Title page uid=page.uid() target=Target::Row(row) title saved>
                <h2>{title}</h2>
            </Title>
        </div>
    }
}

/// Wechselt zwischen Systemeinstellung, hell und dunkel. start.js stellt die Wahl beim Laden her
#[component]
fn ThemeButton() -> impl IntoView {
    const KEY: &str = "theme";
    let root = || document().document_element();
    let theme = RwSignal::new(root().and_then(|r| r.get_attribute("data-theme")));
    let next = move |_| {
        let new = match theme.get_untracked().as_deref() {
            None => Some("light"),
            Some("light") => Some("dark"),
            Some(_) => None,
        };
        let storage = window().local_storage().ok().flatten();
        // Ohne Speicher (etwa blockiert) gilt die Wahl bis zum Neuladen
        if let Some(root) = root() {
            let _ = match new {
                Some(t) => root.set_attribute("data-theme", t),
                None => root.remove_attribute("data-theme"),
            };
        }
        if let Some(storage) = storage {
            let _ = match new {
                Some(t) => storage.set_item(KEY, t),
                None => storage.remove_item(KEY),
            };
        }
        theme.set(new.map(str::to_owned));
    };
    let label = move || match theme.get().as_deref() {
        None => "◐ Auto",
        Some("light") => "☀ Hell",
        Some(_) => "☾ Dunkel",
    };
    view! { <button class="theme" title="Darstellung wechseln" on:click=next>{label}</button> }
}
