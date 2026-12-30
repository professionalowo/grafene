use super::{Boards, Container, EditError, Query, parse};
use grafene_shared::{Color, Kind, Recolor, Rename, Target};
use toml_edit::{Document, DocumentMut, InlineTable, Item, Value};

fn parse_current(text: &str) -> Result<Boards, EditError> {
    parse(text).map_err(|e| EditError::Broken(e.to_string()))
}

fn parse_document(text: &str) -> Result<DocumentMut, EditError> {
    let doc = Document::parse(text).map_err(|e| EditError::Broken(e.to_string()))?;
    Ok(doc.into_mut())
}

fn find(doc: &mut DocumentMut, board: usize, target: Target) -> Option<&mut Item> {
    let board = doc.get_mut("dashboard")?.get_mut(board)?;
    match target {
        Target::Dashboard => Some(board),
        Target::Row(row) => board.get_mut("row")?.get_mut(row),
        Target::Panel { row, index } => {
            let row = board.get_mut("row")?.get_mut(row)?;
            row.get_mut("panel")?.get_mut(index)
        }
    }
}

fn set_value(value: &mut Value, new: &str) {
    let decor = value.decor().clone();
    *value = new.into();
    *value.decor_mut() = decor;
}

fn set_entry(table: &mut Item, key: &str, value: Option<&str>) -> Option<()> {
    let entries = table.as_table_like_mut()?;
    match (value, entries.get_mut(key).and_then(Item::as_value_mut)) {
        (Some(new), Some(old)) => set_value(old, new),
        (Some(new), None) => {
            entries.insert(key, toml_edit::value(new));
        }
        (None, _) => {
            entries.remove(key);
        }
    }
    if let Some(inline) = table.as_inline_table_mut() {
        inline.fmt();
    }
    Some(())
}

pub(super) fn set_title(text: &str, uid: &str, change: &Rename) -> Result<String, EditError> {
    let title = change.new.trim();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err(EditError::Invalid(
            "Der Name muss 1 bis 100 Zeichen lang sein".into(),
        ));
    }
    let board = parse_current(text)?
        .position(uid)
        .ok_or(EditError::Changed)?;
    let mut doc = parse_document(text)?;
    let value = find(&mut doc, board, change.target)
        .and_then(|i| i.get_mut("title")?.as_value_mut())
        .filter(|v| v.as_str() == Some(&change.old))
        .ok_or(EditError::Changed)?;
    set_value(value, title);
    Ok(doc.to_string())
}

pub(super) fn set_color(text: &str, uid: &str, change: &Recolor) -> Result<String, EditError> {
    let boards = parse_current(text)?;
    let board = boards.position(uid).ok_or(EditError::Changed)?;
    let panel = boards.list[board]
        .rows
        .get(change.row)
        .and_then(|r| r.panels.get(change.index))
        .filter(|p| *p.title == *change.title)
        .ok_or(EditError::Changed)?;
    let mut doc = parse_document(text)?;
    if panel.by_container {
        swap_containers(&mut doc, &boards.containers, change)?;
    } else if matches!(panel.kind, Kind::Chart | Kind::Stat) {
        let query = panel.queries.get(change.query).ok_or(EditError::Changed)?;
        let target = Target::Panel {
            row: change.row,
            index: change.index,
        };
        find(&mut doc, board, target)
            .and_then(|item| set_series_color(item, query, change))
            .ok_or(EditError::Changed)?;
    } else {
        return Err(EditError::Invalid(
            "Farben gibt es nur bei Verläufen".into(),
        ));
    }
    let new = doc.to_string();
    parse(&new).map_err(|e| EditError::Invalid(format!("Die Änderung wäre ungültig: {e}")))?;
    Ok(new)
}

/// The place in the list is the color
fn swap_containers(
    doc: &mut DocumentMut,
    containers: &[Container],
    change: &Recolor,
) -> Result<(), EditError> {
    let from = containers
        .iter()
        .position(|c| *c.name() == *change.series)
        .ok_or_else(|| {
            EditError::Invalid(
                "Nur Container aus der Liste containers haben eine eigene Farbe".into(),
            )
        })?;
    let to = Color::auto()
        .position(|color| Some(color) == change.color)
        .filter(|to| *to < containers.len())
        .ok_or_else(|| {
            EditError::Invalid(
                "Diese Farbe ist erst frei, wenn mehr Container in der Liste stehen".into(),
            )
        })?;
    let items = doc["containers"].as_array_mut().ok_or(EditError::Changed)?;
    for (place, container) in [(from, &containers[to]), (to, &containers[from])] {
        set_value(
            items.get_mut(place).ok_or(EditError::Changed)?,
            container.name(),
        );
    }
    Ok(())
}

fn set_series_color(panel: &mut Item, query: &Query, change: &Recolor) -> Option<()> {
    let color = change.color.map(Color::name);
    if query.legend.contains("{{") {
        // The query can return several series, so colors are stored by name
        if panel.get("colors").is_none() {
            panel["colors"] = toml_edit::value(InlineTable::new());
        }
        let colors = &mut panel["colors"];
        set_entry(colors, &change.series, color)?;
        if colors.as_table_like()?.is_empty() {
            set_entry(panel, "colors", None)?;
        }
        return Some(());
    }
    if panel.get("queries").is_none() {
        return set_entry(panel, "color", color);
    }
    match panel.get_mut("queries")?.get_mut(change.query)? {
        // Entries in `[...]` are values, `[[...]]` creates tables
        query @ (Item::Value(_) | Item::Table(_)) => set_entry(query, "color", color),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames() {
        let text = "# top\n[[dashboard]]\nuid = 'x'\ntitle = 'X'\n[[dashboard.row]]\ntitle = 'R'\n[[dashboard.row.panel]]\ntype  = 'stat'\ntitle = 'P' # comment\nquery = 'q'\n";
        let change = |old: &str, new: &str| Rename {
            target: Target::Panel { row: 0, index: 0 },
            old: old.into(),
            new: new.into(),
        };
        let new = set_title(text, "x", &change("P", " CPU \"new\" ")).unwrap();
        assert_eq!(
            &*parse(&new).unwrap().list[0].rows[0].panels[0].title,
            "CPU \"new\""
        );
        let changed: Vec<_> = text
            .lines()
            .zip(new.lines())
            .filter(|(a, b)| a != b)
            .collect();
        assert!(changed.len() == 1 && changed[0].1.ends_with(" # comment"));
        assert_eq!(text.lines().count(), new.lines().count());

        for (target, old, line) in [(Target::Dashboard, "X", 3), (Target::Row(0), "R", 5)] {
            let c = Rename {
                target,
                ..change(old, "New")
            };
            let new = set_title(text, "x", &c).unwrap();
            for (i, (a, b)) in text.lines().zip(new.lines()).enumerate() {
                assert_eq!(a != b, i == line, "{b}");
            }
        }

        for bad in ["  ", "a\nb", &"x".repeat(101)] {
            let result = set_title(text, "x", &change("P", bad));
            assert!(matches!(result, Err(EditError::Invalid(_))), "{bad}");
        }
        let broken = set_title("broken", "x", &change("P", "New"));
        assert!(matches!(broken, Err(EditError::Broken(_))));
        for (uid, c) in [
            ("x", change("Old", "New")),
            ("y", change("P", "New")),
            (
                "x",
                Rename {
                    target: Target::Panel { row: 0, index: 1 },
                    ..change("P", "New")
                },
            ),
        ] {
            assert!(matches!(set_title(text, uid, &c), Err(EditError::Changed)));
        }
    }

    #[test]
    fn recolors() {
        let text = r#"containers = ["a", "b"] # list
[[dashboard]]
uid = "x"
title = "X"
[[dashboard.row]]
title = "R"
[[dashboard.row.panel]]
type = "chart"
title = "Many"
queries = [
  { legend = "one", query = 'q1' }, # first
  { legend = "two", color = "red", query = 'q2' },
]
[[dashboard.row.panel]]
type = "chart"
title = "Names"
query = 'q'
legend = "{{name}}"
[[dashboard.row.panel]]
type = "stat"
title = "Number"
query = 'q'
[[dashboard.row.panel]]
type = "chart"
title = "Container"
query = 'q'
legend = "{{name}}"
by_container = true
"#;
        let titles = ["Many", "Names", "Number", "Container"];
        let set = |text: &str, index: usize, query, series: &str, color| {
            let change = Recolor {
                row: 0,
                index,
                title: titles[index].into(),
                query,
                series: series.into(),
                color,
            };
            set_color(text, "x", &change)
        };
        let green = Some(Color::Green);
        for (index, query, series, color, old, new) in [
            (
                0,
                0,
                "one",
                green,
                "query = 'q1' }",
                "query = 'q1', color = \"green\" }",
            ),
            (0, 1, "two", green, "color = \"red\"", "color = \"green\""),
            (0, 1, "two", None, "color = \"red\", ", ""),
            (
                2,
                0,
                "",
                green,
                "\"Number\"\nquery = 'q'\n",
                "\"Number\"\nquery = 'q'\ncolor = \"green\"\n",
            ),
            (
                3,
                0,
                "a",
                Some(Color::Orange),
                "[\"a\", \"b\"]",
                "[\"b\", \"a\"]",
            ),
        ] {
            assert_eq!(
                set(text, index, query, series, color).unwrap(),
                text.replacen(old, new, 1)
            );
        }
        let one = set(text, 1, 0, "Pi-hole (24 h)", green).unwrap();
        assert!(
            one.contains("legend = \"{{name}}\"\ncolors = { \"Pi-hole (24 h)\" = \"green\" }\n"),
            "{one}"
        );
        let two = set(&one, 1, 0, "b", Some(Color::Gray)).unwrap();
        assert_eq!(
            parse(&two).unwrap().list[0].rows[0].panels[1].colors["b"],
            Color::Gray
        );
        let back = set(
            &set(&two, 1, 0, "b", None).unwrap(),
            1,
            0,
            "Pi-hole (24 h)",
            None,
        );
        assert_eq!(back.unwrap(), text);

        use EditError::{Changed, Invalid};
        assert!(matches!(
            set(text, 3, 0, "a", Some(Color::Red)),
            Err(Invalid(_))
        ));
        assert!(matches!(set(text, 3, 0, "Übrige", green), Err(Invalid(_))));
        assert!(matches!(set(text, 0, 7, "one", green), Err(Changed)));
    }
}
