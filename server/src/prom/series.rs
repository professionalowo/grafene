//! Farben und Zusammenfassen von Kurven.
use crate::boards::{self, Container};
use grafene_shared::{Color, Series};

/// Uebernimmt die Farben aus dashboards.toml
pub(super) fn fix_colors(series: &mut [Series], def: &boards::Panel, query: &boards::Query) {
    // Mehrere Kurven in derselben Farbe waeren nicht zu unterscheiden
    let color = query.color.filter(|_| series.len() == 1);
    for s in series {
        if let Some(color) = def.colors.get(s.name.as_str()).copied().or(color) {
            s.color = color;
            s.fixed = true;
        }
    }
}

/// Kurven ohne feste Farbe bekommen der Reihe nach die noch freien
pub(super) fn assign_colors(series: &mut [Series]) {
    let taken: Vec<_> = series.iter().filter(|s| s.fixed).map(|s| s.color).collect();
    let mut free = Color::auto().filter(|color| !taken.contains(color));
    for s in series.iter_mut().filter(|s| !s.fixed) {
        s.color = free.next().unwrap_or_default();
    }
}

/// Feste Farbe je Dienst, alle anderen Container werden zu einer grauen Kurve addiert
pub(super) fn fold_containers(
    series: Vec<Series>,
    containers: &[Container],
    len: usize,
) -> Vec<Series> {
    let mut known = vec![];
    let mut rest: Option<Series> = None;
    for mut s in series {
        let mut places = containers.iter().zip(Color::auto());
        if let Some((_, color)) = places.find(|(c, _)| c.name() == s.name) {
            s.color = color;
            known.push(s);
            continue;
        }
        let sum = rest.get_or_insert_with(|| Series {
            name: "Übrige".to_owned(),
            points: vec![None; len].into_boxed_slice(),
            ..Series::default()
        });
        for (total, value) in sum.points.iter_mut().zip(s.points) {
            if let Some(value) = value {
                *total = Some(total.unwrap_or(0.0) + value);
            }
        }
    }
    known.sort_by_key(|s| s.color);
    known.extend(rest);
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farben() {
        let mut series: Vec<_> = [None, Some(Color::Blue), None, Some(Color::Gray)]
            .map(|c| Series {
                color: c.unwrap_or_default(),
                fixed: c.is_some(),
                ..Series::default()
            })
            .into();
        assign_colors(&mut series);
        assert_eq!(
            series.iter().map(|s| s.color).collect::<Vec<_>>(),
            [Color::Orange, Color::Blue, Color::Teal, Color::Gray]
        );
    }

    #[test]
    fn container_zusammenfassen() {
        let s = |name: &str, v| Series {
            name: name.into(),
            points: Box::from([v, None]),
            ..Series::default()
        };
        let out = fold_containers(
            vec![
                s("a", Some(1.0)),
                s("b", Some(2.0)),
                s("pihole", None),
                s("jellyfin", None),
            ],
            &["jellyfin", "pihole"].map(|name| Container::try_from(Box::from(name)).unwrap()),
            2,
        );
        let names: Vec<_> = out.iter().map(|s| (s.name.as_str(), s.color)).collect();
        assert_eq!(
            names,
            [
                ("jellyfin", Color::Blue),
                ("pihole", Color::Orange),
                ("Übrige", Color::Gray)
            ]
        );
        assert_eq!(*out[2].points, [Some(3.0), None]);
    }
}
