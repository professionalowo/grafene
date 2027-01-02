use grafene_shared::{Panel, Series};
use smallvec::SmallVec;
use std::sync::Arc;

/// All containers and "Übrige"
pub(super) const USUAL_SERIES: usize = 9;

/// An empty selection shows all. `several` adds or removes `name`, otherwise only `name` stays
pub(super) fn toggle(
    mut shown: Vec<Arc<str>>,
    names: &[Arc<str>],
    name: Arc<str>,
    several: bool,
) -> Vec<Arc<str>> {
    if !several {
        return if matches!(&*shown, [only] if *only == name) {
            vec![]
        } else {
            vec![name]
        };
    }
    if shown.is_empty() {
        shown = names.to_vec();
    }
    if shown.contains(&name) {
        shown.retain(|n| *n != name);
    } else {
        shown.push(name);
    }
    if names.iter().all(|n| shown.contains(n)) {
        shown.clear();
    }
    shown
}

#[derive(PartialEq)]
pub(super) struct Shown {
    pub panel: Arc<Panel>,
    /// Indices into the series of the panel
    places: Box<[usize]>,
}

impl Shown {
    pub fn new(panel: Arc<Panel>, names: &[Arc<str>]) -> Self {
        let all = panel.data.series().iter().enumerate();
        let places = all
            .filter(|(_, s)| names.is_empty() || names.contains(&s.name))
            .map(|(place, _)| place)
            .collect();
        Self { panel, places }
    }

    pub fn series(&self) -> SmallVec<[&Series; USUAL_SERIES]> {
        let series = |place: &usize| &self.panel.data.series()[*place];
        self.places.iter().map(series).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::Data;

    #[test]
    fn selection() {
        let names = ["a", "b", "c"].map(Arc::from);
        let click = |shown: &[&str], name: &str, several| {
            let shown = shown.iter().map(|n| (*n).into()).collect();
            toggle(shown, &names, name.into(), several).join(" ")
        };
        assert_eq!(click(&[], "a", false), "a");
        assert_eq!(click(&["b", "c"], "a", false), "a");
        assert_eq!(click(&["a"], "a", false), "");
        assert_eq!(click(&["a"], "b", true), "a b");
        assert_eq!(click(&[], "b", true), "a c");
        assert_eq!(click(&["a", "c"], "b", true), "");
    }

    #[test]
    fn shown_series() {
        let named = |name: &str| Series {
            name: name.into(),
            ..Series::default()
        };
        let panel = Arc::new(Panel {
            data: Data::Ready {
                now: Box::default(),
                series: vec![named("a"), named("b"), named("c")],
            },
            ..Panel::default()
        });
        let shown = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|n| (*n).into()).collect();
            let shown = Shown::new(panel.clone(), &names);
            let names: Vec<_> = shown.series().iter().map(|s| s.name.clone()).collect();
            names.join(" ")
        };
        assert_eq!(shown(&[]), "a b c");
        assert_eq!(shown(&["c", "a"]), "a c");
    }
}
