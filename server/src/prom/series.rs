use crate::boards::{self, Container};
use grafene_shared::{Color, Finite, Series};
use smallvec::SmallVec;

pub(super) fn fix_colors(series: &mut [Series], def: &boards::Panel, query: &boards::Query) {
    // Several series in the same color would be indistinguishable
    let color = query.color.filter(|_| series.len() == 1);
    for s in series {
        if let Some(color) = def.colors.get(&*s.name).copied().or(color) {
            s.color = color;
            s.fixed = true;
        }
    }
}

pub(super) fn assign_colors(series: &mut [Series]) {
    let taken: SmallVec<[Color; 16]> = series.iter().filter(|s| s.fixed).map(|s| s.color).collect();
    let mut free = Color::auto().filter(|color| !taken.contains(color));
    for s in series.iter_mut().filter(|s| !s.fixed) {
        s.color = free.next().unwrap_or_default();
    }
}

pub(super) fn fold_containers(
    series: Vec<Series>,
    containers: &[Container],
    len: usize,
) -> Vec<Series> {
    let mut known = vec![];
    let mut rest: Option<Series> = None;
    for mut s in series {
        let mut places = containers.iter().zip(Color::auto());
        if let Some((_, color)) = places.find(|(c, _)| *c.name() == *s.name) {
            s.color = color;
            known.push(s);
            continue;
        }
        let sum = rest.get_or_insert_with(|| Series {
            name: "Übrige".into(),
            points: vec![None; len].into_boxed_slice(),
            ..Series::default()
        });
        for (total, value) in sum.points.iter_mut().zip(s.points) {
            if let Some(value) = value {
                *total = Finite::new(total.map_or(0.0, Finite::get) + value.get());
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
    fn assigns_colors() {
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
    fn folds_containers() {
        let s = |name: &str, v| Series {
            name: name.into(),
            points: Box::from([v, None]),
            ..Series::default()
        };
        let out = fold_containers(
            vec![
                s("a", Finite::new(1.0)),
                s("b", Finite::new(2.0)),
                s("pihole", None),
                s("jellyfin", None),
            ],
            &["jellyfin", "pihole"].map(|name| Container::try_from(Box::from(name)).unwrap()),
            2,
        );
        let names: Vec<_> = out.iter().map(|s| (&*s.name, s.color)).collect();
        assert_eq!(
            names,
            [
                ("jellyfin", Color::Blue),
                ("pihole", Color::Orange),
                ("Übrige", Color::Gray)
            ]
        );
        assert_eq!(*out[2].points, [Finite::new(3.0), None]);
    }

    #[test]
    fn folds_listed_containers_without_a_color() {
        let colors = Color::auto().count();
        let names: Vec<_> = (0..colors + 2).map(|i| format!("c{i}")).collect();
        let series = names.iter().map(|name| Series {
            name: name.as_str().into(),
            points: Box::from([Finite::new(1.0)]),
            ..Series::default()
        });
        let containers: Vec<_> = names
            .iter()
            .map(|name| Container::try_from(Box::from(name.as_str())).unwrap())
            .collect();
        let out = fold_containers(series.collect(), &containers, 1);
        assert_eq!(out.len(), colors + 1);
        assert_eq!(
            (&*out[colors].name, out[colors].color),
            ("Übrige", Color::Gray)
        );
        assert_eq!(*out[colors].points, [Finite::new(2.0)]);
    }
}
