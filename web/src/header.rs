//! Kopfzeile: Navigation, Zeitraum, Aktualisierung, Farbschema und Abmelden.
use crate::{
    View,
    settings::{Select, Setting},
    theme::ThemeSwitch,
    title::{MenuAt, Page, Title, hint, open_menu},
};
use gloo_net::http::Request;
use grafene_shared::{BoardInfo, Target};
use leptos::{html, prelude::*, task::spawn_local};
use std::sync::Arc;

#[component]
pub fn Header(
    page: Page,
    boards: RwSignal<Vec<BoardInfo>>,
    selected: RwSignal<Option<Arc<str>>>,
    range: Setting,
    interval: Setting,
    error: RwSignal<Option<String>>,
) -> impl IntoView {
    let logout = move |_| {
        spawn_local(async move {
            match Request::post("/api/logout").send().await {
                Ok(r) if r.ok() => page.view.set(View::Login),
                _ => error.set(Some("Abmelden fehlgeschlagen".to_owned())),
            }
        });
    };
    view! {
        <header>
            <Navigation page boards selected />
            <div class="choice">
                <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <circle cx="12" cy="12" r="9" />
                    <path d="M12 7v5l3.5 2" />
                </svg>
                <Select setting=range title="Zeitraum" label="Zeitraum" />
            </div>
            <div class="choice">
                <button title="Jetzt aktualisieren" aria-label="Jetzt aktualisieren" on:click=move |_| page.refresh.run(())>
                    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M20 11a8 8 0 0 0-14.3-4L3 9.5M3 4v5.5h5.5M4 13a8 8 0 0 0 14.3 4l2.7-2.5M21 20v-5.5h-5.5" />
                    </svg>
                </button>
                <Select setting=interval title="Automatisch aktualisieren" label="Aktualisierung" />
            </div>
            <ThemeSwitch />
            <button on:click=logout>"Abmelden"</button>
        </header>
    }
}

#[component]
fn Navigation(
    page: Page,
    boards: RwSignal<Vec<BoardInfo>>,
    selected: RwSignal<Option<Arc<str>>>,
) -> impl IntoView {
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
    view! {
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
    }
}
