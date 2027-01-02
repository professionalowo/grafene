use crate::icons::{CHECK, CROSS, EXCLAMATION, INFO, icon};
use grafene_shared::{Kind, Level, Panel, format::format};
use leptos::prelude::*;
use std::sync::Arc;

pub(super) const fn class(level: Option<Level>) -> &'static str {
    match level {
        Some(Level::Good) => "Good",
        Some(Level::Warn) => "Warn",
        Some(Level::Critical) => "Critical",
        None => "",
    }
}

/// Icon and text, so the state never depends on color alone
pub(super) fn mark(classes: &str, level: Level, text: impl IntoView) -> impl IntoView {
    let symbol = match level {
        Level::Good => CHECK,
        Level::Warn => EXCLAMATION,
        Level::Critical => CROSS,
    };
    view! {
        <span class=format!("{classes} {}", class(Some(level)))><i>{icon(symbol)}</i>{text}</span>
    }
}

const fn rating(level: Level) -> &'static str {
    match level {
        Level::Good => "normal",
        Level::Warn => "erhöht",
        Level::Critical => "kritisch",
    }
}

pub(super) fn badge(level: Option<Level>) -> impl IntoView {
    level.map(|level| mark("level", level, rating(level)))
}

/// Which values get which rating, only for panels that show one
fn limits(p: &Panel) -> Vec<(Level, String)> {
    if !matches!(p.kind, Kind::Stat | Kind::Gauge | Kind::Bars) {
        return vec![];
    }
    let text = |sign, value| format!("{sign} {}", format(value, p.unit, None));
    let lowest = p.steps.first().zip(p.steps.get(1));
    let lowest = lowest.map(|(step, next)| (step.level, text("<", next.from)));
    let others = p.steps.iter().skip(1);
    let others = others.map(|step| (step.level, text(">=", step.from)));
    lowest.into_iter().chain(others).collect()
}

#[derive(Clone, PartialEq)]
pub(super) struct Note {
    desc: Arc<str>,
    limits: Vec<(Level, String)>,
}

impl Note {
    pub fn of(panel: &Panel) -> Option<Self> {
        let (desc, limits) = (panel.desc.clone(), limits(panel));
        (!desc.is_empty() || !limits.is_empty()).then_some(Self { desc, limits })
    }

    pub fn view(self) -> impl IntoView {
        let desc = (!self.desc.is_empty()).then(|| view! { <span>{self.desc}</span> });
        let row = |(level, limit)| view! { <span>{mark("level", level, rating(level))}<b>{limit}</b></span> };
        let limits: Vec<_> = self.limits.into_iter().map(row).collect();
        let limits = (!limits.is_empty()).then(|| view! { <span class="limits">{limits}</span> });
        view! { <span class="info" tabindex="0">{icon(INFO)}<span role="note">{desc}{limits}</span></span> }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::{Step, Unit};

    #[test]
    fn limits_of_a_panel() {
        let texts = |kind, steps: &[(f64, Level)]| -> Vec<String> {
            let steps = steps.iter().map(|(from, level)| Step::new(*from, *level));
            let panel = Panel {
                kind,
                unit: Unit::Percent,
                steps: steps.collect(),
                ..Panel::default()
            };
            let limits = limits(&panel).into_iter();
            limits
                .map(|(l, text)| format!("{} {text}", rating(l)))
                .collect()
        };
        let above = [
            (f64::MIN, Level::Good),
            (70.0, Level::Warn),
            (90.0, Level::Critical),
        ];
        assert_eq!(
            texts(Kind::Gauge, &above),
            ["normal < 70 %", "erhöht >= 70 %", "kritisch >= 90 %"]
                .map(|t| t.replace(" %", "\u{a0}%"))
        );
        let below = [(f64::MIN, Level::Critical), (10.0, Level::Good)];
        assert_eq!(texts(Kind::Stat, &below).len(), 2);
        assert!(texts(Kind::Stat, &[]).is_empty());
        assert!(texts(Kind::Chart, &above).is_empty());
    }
}
