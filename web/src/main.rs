mod chart;
mod colors;
mod panel;
mod plot;
mod title;

use gloo_net::http::{Request, Response};
use grafene_shared::{Board, BoardInfo, DEFAULT_RANGE, Login, RANGES, Target};
use leptos::{ev, html, prelude::*, task::spawn_local};
use std::time::Duration;
use title::{MenuAt, Page, Title, hint, open_menu};
use wasm_bindgen::{JsCast, prelude::Closure};

/// Abstaende der Aktualisierung in Sekunden, 0 = nur von Hand
const INTERVALS: [(u64, &str); 6] = [
    (0, "Aus"),
    (10, "10s"),
    (30, "30s"),
    (60, "1m"),
    (300, "5m"),
    (900, "15m"),
];
const DEFAULT_INTERVAL: u64 = 60;

/// Einstellungen dieses Browsers. Ohne Speicher (etwa blockiert) gelten sie bis zum Neuladen
fn load_setting(key: &str) -> Option<String> {
    window().local_storage().ok()??.get_item(key).ok()?
}
fn save_setting(key: &str, value: &str) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _ = storage.set_item(key, value);
    }
}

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

/// Ob die Seite gerade dunkel ist, egal ob vom System oder vom Schalter
#[derive(Clone, Copy)]
pub struct Dark(pub RwSignal<bool>);

const THEME: &str = "data-theme";

fn chosen_theme() -> Option<String> {
    document().document_element()?.get_attribute(THEME)
}

fn watch_theme() -> Dark {
    let system = window()
        .match_media("(prefers-color-scheme: dark)")
        .ok()
        .flatten();
    let is_dark = {
        let system = system.clone();
        move || match chosen_theme() {
            Some(theme) => theme == "dark",
            None => system.as_ref().is_some_and(|s| s.matches()),
        }
    };
    let dark = RwSignal::new(is_dark());
    // Leiste des Browsers wie die Kopfzeile, siehe --surface in style.css
    Effect::new(move || {
        let color = if dark.get() { "#191919" } else { "#fff" };
        if let Ok(Some(meta)) = document().query_selector("meta[name=theme-color]") {
            let _ = meta.set_attribute("content", color);
        }
    });
    if let Some(system) = system {
        let changed = Closure::<dyn FnMut()>::new(move || dark.set(is_dark()));
        system.set_onchange(Some(changed.as_ref().unchecked_ref()));
        // Gilt, solange die Seite offen ist. Das Objekt muss dafuer ebenfalls leben bleiben
        changed.forget();
        std::mem::forget(system);
    }
    Dark(dark)
}

#[component]
fn App() -> impl IntoView {
    provide_context(watch_theme());
    provide_context(plot::start_renderer());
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
                .find(|b| *b.uid == *wanted)
                .or(b.first())
                .map(|b| b.uid.clone())
        })
    };
    let selected = RwSignal::new(current());
    let saved = load_setting("range").and_then(|s| s.parse().ok());
    let saved = saved.filter(|s| RANGES.iter().any(|(seconds, _)| seconds == s));
    let range = RwSignal::new(saved.unwrap_or(DEFAULT_RANGE));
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
    // Am Handy laesst sich die Navigation seitlich schieben, das offene Dashboard in die Mitte holen
    let nav = NodeRef::<html::Nav>::new();
    Effect::new(move || {
        selected.track();
        boards.track();
        request_animation_frame(move || {
            let Some(nav) = nav.try_get_untracked().flatten() else {
                return;
            };
            if let Ok(Some(link)) = nav.query_selector("[aria-current]") {
                let (link, view) = (
                    link.get_bounding_client_rect(),
                    nav.get_bounding_client_rect(),
                );
                let offset = link.left() + link.width() / 2.0 - view.left() - view.width() / 2.0;
                nav.set_scroll_left(nav.scroll_left() + offset as i32);
            }
        });
    });
    let on_hash = window_event_listener(ev::hashchange, move |_| {
        selected.set(current());
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    let saved = load_setting("refresh").and_then(|s| s.parse().ok());
    let saved = saved.filter(|s| INTERVALS.iter().any(|(seconds, _)| seconds == s));
    let interval = RwSignal::new(saved.unwrap_or(DEFAULT_INTERVAL));
    Effect::new(move || {
        let seconds = interval.get();
        if seconds == 0 {
            return;
        }
        let timer = set_interval_with_handle(
            move || {
                if !document().hidden() {
                    refresh.run(());
                }
            },
            Duration::from_secs(seconds),
        );
        // Laeuft auch vor jedem Neustart mit anderem Abstand
        on_cleanup(move || {
            if let Ok(timer) = timer {
                timer.clear();
            }
        });
    });
    let choose_range = move |e| {
        let value = event_target_value(&e);
        if let Ok(seconds) = value.parse() {
            save_setting("range", &value);
            range.set(seconds);
        }
    };
    let choose_interval = move |e| {
        let value = event_target_value(&e);
        if let Ok(seconds) = value.parse() {
            save_setting("refresh", &value);
            interval.set(seconds);
        }
    };
    // Zurueck im Tab: sofort aktuelle Werte statt der alten
    let on_visible = window_event_listener(ev::visibilitychange, move |_| {
        if !document().hidden() && interval.get_untracked() != 0 {
            refresh.run(());
        }
    });
    // Nach einem Funkloch nicht auf den naechsten Abruf warten
    let on_online = window_event_listener(ev::online, move |_| refresh.run(()));
    on_cleanup(move || {
        on_hash.remove();
        on_online.remove();
        on_visible.remove();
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
                    .map(|p| (p.kind, p.desc.clone(), p.size))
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
            <nav node_ref=nav>
                {move || boards.get().into_iter().enumerate().map(|(i, b)| {
                    let href = format!("#{}", b.uid);
                    if selected.with(|s| s.as_ref() != Some(&b.uid)) {
                        return view! { <a href=href>{b.title}</a> }.into_any();
                    }
                    let saved = Callback::new(move |new| boards.update(|b| b[i].title = new));
                    let title = b.title.clone();
                    let menu = MenuAt::closed();
                    view! {
                        <Title page uid=b.uid target=Target::Dashboard title=b.title saved menu>
                            <a href=href.clone() aria-current="page" title=hint(page, "Klick oder Rechtsklick zum Umbenennen") on:click=open_menu(page, menu) on:contextmenu=open_menu(page, menu)>{title.clone()}</a>
                        </Title>
                    }
                    .into_any()
                }).collect_view()}
            </nav>
            <div class="choice">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <circle cx="12" cy="12" r="9" />
                    <path d="M12 7v5l3.5 2" />
                </svg>
                <select title="Zeitraum" aria-label="Zeitraum"
                    on:change=choose_range>
                    {RANGES.map(|(seconds, label)| view! {
                        <option value=seconds.to_string() selected=seconds == range.get_untracked()>{label}</option>
                    }).collect_view()}
                </select>
            </div>
            <div class="choice">
                <button title="Jetzt aktualisieren" aria-label="Jetzt aktualisieren" on:click=move |_| refresh.run(())>
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M20 11a8 8 0 0 0-14.3-4L3 9.5M3 4v5.5h5.5M4 13a8 8 0 0 0 14.3 4l2.7-2.5M21 20v-5.5h-5.5" />
                    </svg>
                </button>
                <select title="Automatisch aktualisieren" aria-label="Aktualisierung" on:change=choose_interval>
                    {INTERVALS.map(|(seconds, label)| view! {
                        <option value=seconds.to_string() selected=seconds == interval.get_untracked()>{label}</option>
                    }).collect_view()}
                </select>
            </div>
            <ThemeSwitch />
            <button on:click=logout>"Abmelden"</button>
        </header>
        {move || error.get().map(|e| view! {
            <div class="notice failed" role="alert">{e} ". Die Werte unten sind nicht aktuell."</div>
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
    let menu = MenuAt::closed();
    view! {
        <div class="section" on:contextmenu=open_menu(page, menu)>
            <Title page uid=page.uid() target=Target::Row(row) title saved menu>
                <h2 tabindex="0" class:editable=page.editable() title=hint(page, "Klick oder Rechtsklick zum Umbenennen") on:click=open_menu(page, menu)>{title}</h2>
            </Title>
        </div>
    }
}

/// Folgt dem System, bis man ihn umlegt. start.js stellt die Wahl beim Laden wieder her
#[component]
fn ThemeSwitch() -> impl IntoView {
    let dark = expect_context::<Dark>().0;
    let toggle = move |_| {
        let new = !dark.get_untracked();
        let name = if new { "dark" } else { "light" };
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute(THEME, name);
        }
        save_setting("theme", name);
        dark.set(new);
    };
    view! {
        <button class="switch" role="switch" title="Dunkle Darstellung" aria-label="Dunkle Darstellung"
            aria-checked=move || dark.get().to_string() on:click=toggle>
            // Gezeichnet statt als Schriftzeichen, die sitzen je nach Schriftart nicht mittig
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <circle cx="12" cy="12" r="4.5" />
                <path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
            </svg>
            <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M21 12.8A9 9 0 1 1 11.2 3 7 7 0 0 0 21 12.8z" />
            </svg>
        </button>
    }
}
