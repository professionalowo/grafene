use crate::{
    View,
    error::RequestError,
    flag, get,
    header::Header,
    page::Page,
    panel::PanelView,
    settings::Setting,
    title::{Heading, Title},
};
use futures_channel::oneshot;
use grafene_shared::{Board, BoardInfo, Data, Target};
use leptos::{ev, prelude::*, task::spawn_local};
use std::{sync::Arc, time::Duration};

fn hash() -> String {
    window()
        .location()
        .hash()
        .unwrap_or_default()
        .trim_start_matches('#')
        .to_owned()
}

fn board_url(uid: &str, range: u32) -> String {
    let name = if uid.is_empty() { "" } else { "/" };
    format!("/api/board{name}{uid}?range={range}")
}

/// The board shows only its layout, the first values are on their way
fn is_pending(board: &Board) -> bool {
    let mut panels = board.rows.iter().flat_map(|row| &row.panels);
    panels.any(|panel| panel.data == Data::Pending)
}

/// Requested together with the list of boards, before it is known whether the address names one of them
#[derive(Clone, Copy, Default)]
pub struct FirstBoard(StoredValue<Option<oneshot::Receiver<Option<Board>>>>);

impl FirstBoard {
    pub fn request(self) {
        let (sender, receiver) = oneshot::channel();
        self.0.set_value(Some(receiver));
        let url = board_url(&hash(), Setting::range().seconds.get_untracked());
        spawn_local(async move {
            let _ = sender.send(get(&url).await.ok());
        });
    }

    fn take(self) -> Option<oneshot::Receiver<Option<Board>>> {
        self.0.try_update_value(Option::take).flatten()
    }
}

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
        // Also runs before every restart with a new interval
        on_cleanup(move || {
            if let Ok(timer) = timer {
                timer.clear();
            }
        });
    });
    let on_visible = window_event_listener(ev::visibilitychange, move |_| {
        if !document().hidden() && interval.get_untracked() != 0 {
            refresh.run(());
        }
    });
    let on_online = window_event_listener(ev::online, move |_| refresh.run(()));
    on_cleanup(move || {
        on_visible.remove();
        on_online.remove();
    });
}

#[component]
pub fn Dashboards(
    boards: Vec<BoardInfo>,
    first: FirstBoard,
    view: RwSignal<View>,
) -> impl IntoView {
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
    let loading = Memo::new(move |_| board.with(|b| b.as_ref().is_none_or(is_pending)));
    let stale = RwSignal::new(false);
    let error = RwSignal::new(None::<RequestError>);
    // Counts requests, so a slow old response cannot overwrite a newer one
    let request = StoredValue::new(0u32);

    let refresh = Callback::new(move |()| {
        let Some(uid) = selected.get_untracked() else {
            return;
        };
        let url = board_url(&uid, range.seconds.get_untracked());
        let first = first.take();
        let id = request.get_value() + 1;
        request.set_value(id);
        spawn_local(async move {
            let first = match first {
                Some(first) => first.await.ok().flatten(),
                None => None,
            };
            let result = match first.filter(|b| b.uid == uid) {
                Some(board) => Ok(board),
                None => get(&url).await,
            };
            // The signals are gone after logging out
            if request.try_get_value() != Some(id) {
                return;
            }
            match result {
                Ok(new) => {
                    board.set(Some(new));
                    error.set(None);
                    stale.set(false);
                }
                Err(RequestError::LoggedOut) => view.set(View::Login),
                Err(e) => error.set(Some(e)),
            }
        });
    });

    Effect::new(move || {
        let uid = selected.get();
        range.seconds.track();
        if board.with_untracked(|b| b.as_ref().map(|b| &b.uid) == uid.as_ref()) {
            stale.set(!loading.get_untracked());
        } else {
            board.update(|board| {
                boards.with_untracked(|b| {
                    if let Some(info) = b.iter().find(|b| Some(&b.uid) == uid.as_ref()) {
                        *board = Some(Board {
                            uid: info.uid.clone(),
                            rows: info.rows.clone(),
                            ..board.take().unwrap_or_default()
                        });
                    }
                });
            });
            stale.set(false);
        }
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
        boards,
        board,
        refresh,
        view,
    };

    view! {
        <Header page selected range interval error />
        {move || error.get().map(|e| view! {
            <div class="notice failed" role="alert">{e.to_string()} ". Die Werte unten sind nicht aktuell."</div>
        })}
        {move || config_error.get().map(|e| view! {
            <div class="notice" role="alert">
                "dashboards.toml ist fehlerhaft, es gilt der letzte gültige Stand:" <pre>{e}</pre>
            </div>
        })}
        <main class:stale=move || stale.get() aria-busy=move || flag(loading.get())>
            <Rows page />
        </main>
    }
}

#[component]
fn Rows(page: Page) -> impl IntoView {
    let board = page.board;
    // Rebuild only when the layout changes, otherwise tooltips close on every refresh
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
    let saved = Callback::new(move |new: Arc<str>| {
        page.edit_rows(|rows| {
            if let Some(r) = rows.get_mut(row) {
                r.title = Arc::clone(&new);
            }
        });
    });
    view! {
        <div class="section">
            <Title page uid=page.uid() target=Target::Row(row) title saved heading=Heading::Section />
        </div>
    }
}
