//! Die Seite nach dem Anmelden: haelt das offene Dashboard und seine Werte aktuell.
use crate::{
    Failure, View, get,
    header::Header,
    panel::PanelView,
    settings::Setting,
    title::{MenuAt, Page, Title, hint, open_menu},
};
use grafene_shared::{Board, BoardInfo, Target};
use leptos::{ev, prelude::*, task::spawn_local};
use std::time::Duration;

fn hash() -> String {
    window()
        .location()
        .hash()
        .unwrap_or_default()
        .trim_start_matches('#')
        .to_owned()
}

/// Holt in festen Abstaenden neue Werte, und sofort, wenn sie laenger ausgeblieben sind
fn auto_refresh(interval: RwSignal<u32>, refresh: Callback<()>) {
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
            Duration::from_secs(seconds.into()),
        );
        // Laeuft auch vor jedem Neustart mit anderem Abstand
        on_cleanup(move || {
            if let Ok(timer) = timer {
                timer.clear();
            }
        });
    });
    // Zurueck im Tab: sofort aktuelle Werte statt der alten
    let on_visible = window_event_listener(ev::visibilitychange, move |_| {
        if !document().hidden() && interval.get_untracked() != 0 {
            refresh.run(());
        }
    });
    // Nach einem Funkloch nicht auf den naechsten Abruf warten
    let on_online = window_event_listener(ev::online, move |_| refresh.run(()));
    on_cleanup(move || {
        on_visible.remove();
        on_online.remove();
    });
}

#[component]
pub fn Dashboards(boards: Vec<BoardInfo>, view: RwSignal<View>) -> impl IntoView {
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
    let range = Setting::range();
    let interval = Setting::interval();
    let board = RwSignal::new(None::<Board>);
    let stale = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Zaehlt Anfragen, damit eine langsame alte Antwort keine neuere ueberschreibt
    let request = StoredValue::new(0u32);

    let refresh = Callback::new(move |()| {
        let Some(uid) = selected.get_untracked() else {
            return;
        };
        let url = format!("/api/board/{uid}?range={}", range.seconds.get_untracked());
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
        range.seconds.track();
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
    auto_refresh(interval.seconds, refresh);
    let on_hash = window_event_listener(ev::hashchange, move |_| {
        selected.set(current());
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    on_cleanup(move || on_hash.remove());
    let config_error = Memo::new(move |_| board.with(|b| b.as_ref()?.config_error.clone()));
    let page = Page {
        board,
        refresh,
        view,
    };

    view! {
        <Header page boards selected range interval error />
        {move || error.get().map(|e| view! {
            <div class="notice failed" role="alert">{e} ". Die Werte unten sind nicht aktuell."</div>
        })}
        {move || config_error.get().map(|e| view! {
            <div class="notice" role="alert">
                "dashboards.toml ist fehlerhaft, es gilt der letzte gültige Stand:" <pre>{e}</pre>
            </div>
        })}
        <main class:stale=move || stale.get()>
            <Rows page />
        </main>
    }
}

/// Alle Zeilen mit ihren Panels
#[component]
fn Rows(page: Page) -> impl IntoView {
    let board = page.board;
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

    view! {
        {move || layout.get().map(|(_, rows)| {
            rows.into_iter().enumerate().map(|(r, panels)| view! {
                <section>
                    <SectionTitle page row=r />
                    <div class="row">
                        {(0..panels.len()).map(|p| view! { <PanelView page row=r index=p /> }).collect_view()}
                    </div>
                </section>
            }).collect_view()
        })}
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
