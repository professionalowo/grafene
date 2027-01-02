use crate::{
    View,
    error::RequestError,
    icons::{CLOCK, LOGOUT, REFRESH, icon},
    page::Page,
    settings::{Select, Setting},
    theme::ThemeSwitch,
    title::{Heading, Title},
};
use gloo_net::http::Request;
use grafene_shared::Target;
use leptos::{html, prelude::*, task::spawn_local};
use std::sync::Arc;

#[component]
pub fn Header(
    page: Page,
    selected: RwSignal<Option<Arc<str>>>,
    range: Setting,
    interval: Setting,
    error: RwSignal<Option<RequestError>>,
) -> impl IntoView {
    let logout = move |_| {
        spawn_local(async move {
            match Request::post("/api/logout").send().await {
                Ok(r) if r.ok() => page.view.set(View::Login),
                _ => error.set(Some(RequestError::LogoutFailed)),
            }
        });
    };
    view! {
        <header>
            <Navigation page selected />
            <div class="tools">
                <div class="choice">
                    {icon(CLOCK)}
                    <Select setting=range title="Zeitraum" label="Zeitraum" />
                </div>
                <div class="choice">
                    <button title="Jetzt aktualisieren" aria-label="Jetzt aktualisieren" on:click=move |_| page.refresh.run(())>
                        {icon(REFRESH)}
                    </button>
                    <Select setting=interval title="Automatisch aktualisieren" label="Aktualisierung" />
                </div>
                <ThemeSwitch />
                <button class="logout" title="Abmelden" aria-label="Abmelden" on:click=logout>{icon(LOGOUT)}</button>
            </div>
        </header>
    }
}

#[component]
fn Navigation(page: Page, selected: RwSignal<Option<Arc<str>>>) -> impl IntoView {
    let boards = page.boards;
    // On phones the navigation scrolls sideways, so center the open dashboard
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
            {move || boards.with(|list| list.iter().enumerate().map(|(i, b)| {
                let href = format!("#{}", b.uid);
                if selected.with(|s| s.as_ref() != Some(&b.uid)) {
                    return view! { <a href=href>{b.title.clone()}</a> }.into_any();
                }
                let saved = Callback::new(move |new| boards.update(|b| b[i].title = new));
                view! {
                    <Title page uid=b.uid.clone() target=Target::Dashboard title=b.title.clone() saved heading=Heading::Link(href) />
                }
                .into_any()
            }).collect_view())}
        </nav>
    }
}
