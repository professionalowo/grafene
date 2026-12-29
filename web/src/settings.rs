//! Einstellungen dieses Browsers. Ohne Speicher (etwa blockiert) gelten sie bis zum Neuladen.
use grafene_shared::{DEFAULT_RANGE, RANGES};
use leptos::prelude::*;

/// Abstaende der Aktualisierung in Sekunden, 0 = nur von Hand
const INTERVALS: [(u32, &str); 6] = [
    (0, "Aus"),
    (10, "10s"),
    (30, "30s"),
    (60, "1m"),
    (300, "5m"),
    (900, "15m"),
];
const DEFAULT_INTERVAL: u32 = 60;

fn load(key: &str) -> Option<String> {
    window().local_storage().ok()??.get_item(key).ok()?
}

pub fn save(key: &str, value: &str) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _ = storage.set_item(key, value);
    }
}

/// Auswahl aus festen Zeitspannen in Sekunden, die sich der Browser merkt
#[derive(Clone, Copy)]
pub struct Setting {
    key: &'static str,
    choices: &'static [(u32, &'static str)],
    pub seconds: RwSignal<u32>,
}

impl Setting {
    pub fn range() -> Self {
        Self::new("range", &RANGES, DEFAULT_RANGE)
    }

    pub fn interval() -> Self {
        Self::new("refresh", &INTERVALS, DEFAULT_INTERVAL)
    }

    fn new(key: &'static str, choices: &'static [(u32, &'static str)], default: u32) -> Self {
        let saved = load(key).and_then(|s| s.parse().ok());
        let saved = saved.filter(|s| choices.iter().any(|(seconds, _)| seconds == s));
        Self {
            key,
            choices,
            seconds: RwSignal::new(saved.unwrap_or(default)),
        }
    }
}

#[component]
pub fn Select(setting: Setting, title: &'static str, label: &'static str) -> impl IntoView {
    let choose = move |e| {
        let value = event_target_value(&e);
        if let Ok(seconds) = value.parse() {
            save(setting.key, &value);
            setting.seconds.set(seconds);
        }
    };
    let current = setting.seconds.get_untracked();
    let options = setting.choices.iter().map(|(seconds, text)| {
        view! { <option value=seconds.to_string() selected=*seconds == current>{*text}</option> }
    });
    view! {
        <select title=title aria-label=label on:change=choose>{options.collect_view()}</select>
    }
}
