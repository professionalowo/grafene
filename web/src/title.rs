use crate::{
    View,
    icons::{CHECK, CROSS, icon},
    plot::Position,
};
use gloo_net::http::Request;
use grafene_shared::{Board, BoardInfo, Rename, Row, Target};
use leptos::{ev, html, prelude::*, task::spawn_local};
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Copy)]
pub struct Page {
    pub boards: RwSignal<Vec<BoardInfo>>,
    pub board: RwSignal<Option<Board>>,
    /// The board shows only its layout, the first values are on their way
    pub loading: Memo<bool>,
    pub refresh: Callback<()>,
    pub view: RwSignal<View>,
}

impl Page {
    /// `refresh` also discards a running request with the old state
    pub async fn save(
        self,
        url: &str,
        change: &impl serde::Serialize,
    ) -> Result<(), Cow<'static, str>> {
        let result = match Request::put(url).json(change) {
            Ok(request) => request.send().await,
            Err(e) => Err(e),
        };
        match result {
            Ok(r) if r.status() == 204 => Ok(()),
            Ok(r) if r.status() == 401 => {
                self.view.set(View::Login);
                Err("Bitte neu anmelden".into())
            }
            Ok(r) if matches!(r.status(), 403 | 409 | 422 | 500) => Err(r
                .text()
                .await
                .map_or("Nicht gespeichert".into(), Cow::Owned)),
            Ok(r) => Err(format!("Server antwortet mit Fehler {}", r.status()).into()),
            Err(_) => Err("Server nicht erreichbar".into()),
        }
    }

    /// Also changes the layout in `boards`, which is shown when returning to this board
    pub fn edit_rows(self, edit: impl Fn(&mut [Row])) {
        let uid = self.uid().get_untracked();
        self.boards.update(|boards| {
            if let Some(b) = boards.iter_mut().find(|b| b.uid == uid) {
                edit(&mut b.rows);
            }
        });
        self.board.update(|b| {
            if let Some(b) = b {
                edit(&mut b.rows);
            }
        });
    }

    pub fn editable(self) -> Memo<bool> {
        let board = self.board;
        Memo::new(move |_| board.with(|b| b.as_ref().is_some_and(|b| b.editable)))
    }

    pub fn uid(self) -> Signal<Arc<str>> {
        let board = self.board;
        Signal::derive(move || {
            board.with(|b| b.as_ref().map(|b| b.uid.clone()).unwrap_or_default())
        })
    }
}

#[derive(Clone)]
pub enum Heading {
    Section,
    Panel,
    Link(String),
}

#[component]
pub fn Title(
    page: Page,
    #[prop(into)] uid: Signal<Arc<str>>,
    target: Target,
    #[prop(into)] title: Signal<Arc<str>>,
    saved: Callback<Arc<str>>,
    heading: Heading,
) -> impl IntoView {
    let editable = page.editable();
    let menu = RwSignal::new(None::<Position>);
    let open = move |event: ev::MouseEvent| {
        if editable.get_untracked() {
            event.prevent_default();
            menu.set(Some(Position {
                x: event.client_x() as f32,
                y: event.client_y() as f32,
            }));
        }
    };
    let text = move || {
        let hint = move || {
            editable
                .get()
                .then_some("Klick oder Rechtsklick zum Umbenennen")
        };
        let attributes = view! { <{..} title=hint on:click=open on:contextmenu=open /> };
        match heading.clone() {
            Heading::Section => {
                view! { <h2 tabindex="0" class:editable=move || editable.get() {..attributes}>{title}</h2> }
                    .into_any()
            }
            Heading::Panel => {
                view! { <h3 tabindex="0" class:editable=move || editable.get() {..attributes}>{title}</h3> }
                    .into_any()
            }
            Heading::Link(href) => {
                view! { <a href=href aria-current="page" {..attributes}>{title}</a> }.into_any()
            }
        }
    };
    let entry = NodeRef::<html::Button>::new();
    Effect::new(move || {
        if let Some(entry) = entry.get() {
            let _ = entry.focus();
        }
    });
    // The name that editing started with
    let editing = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<Cow<'static, str>>);
    let busy = RwSignal::new(false);
    let input = NodeRef::<html::Input>::new();
    Effect::new(move || {
        if let Some(input) = input.get() {
            let _ = input.focus();
            input.select();
        }
    });
    let close = move || {
        editing.set(None);
        error.set(None);
    };
    let save = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let (Some(old), Some(input)) = (editing.get_untracked(), input.get_untracked()) else {
            return;
        };
        let new = input.value().trim().to_owned();
        if busy.get_untracked() {
            return;
        }
        if new == old {
            return close();
        }
        let uid = uid.get_untracked();
        busy.set(true);
        spawn_local(async move {
            let change = Rename { target, old, new };
            let result = page.save(&format!("/api/board/{uid}/title"), &change).await;
            // The dashboard may have been switched in the meantime
            if busy.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(()) => {
                    saved.run(change.new.into());
                    close();
                    page.refresh.run(());
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };
    move || {
        match editing.get() {
        Some(old) => view! {
            <form class="rename" on:submit=save
                on:keydown=move |e| if e.key() == "Escape" { close() }>
                <input node_ref=input value=old maxlength="100" required aria-label="Neuer Name" />
                <button disabled=move || busy.get() title="Speichern" aria-label="Speichern">{icon(CHECK)}</button>
                <button type="button" title="Abbrechen" aria-label="Abbrechen" on:click=move |_| close()>{icon(CROSS)}</button>
                {move || error.get().map(|e| view! { <div role="alert">{e}</div> })}
            </form>
        }
        .into_any(),
        None => view! {
            {text()}
            {move || menu.get().map(|Position { x, y }| view! {
                <div class="backdrop" on:click=move |_| menu.set(None) on:wheel=move |_| menu.set(None)
                    on:touchmove=move |_| menu.set(None)
                    on:contextmenu=move |e| { e.prevent_default(); e.stop_propagation(); menu.set(None) }></div>
                <div class="menu" role="menu" style=format!("left: min({x}px, 100vw - 150px); top: min({y}px, 100vh - 50px)")
                    on:keydown=move |e| if e.key() == "Escape" || e.key() == "Tab" { menu.set(None) }>
                    <button node_ref=entry role="menuitem"
                        on:click=move |_| { menu.set(None); editing.set(Some(title.get_untracked().to_string())) }>"Umbenennen"</button>
                </div>
            })}
        }
        .into_any(),
    }
    }
}
